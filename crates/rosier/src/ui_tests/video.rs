//! Videos, motion photos and picture in picture.

use super::*;
use crate::entries::nr;

/// The picture in picture window takes Space, Left and Right for the
/// focused pane.
#[gpui::test]
fn picture_in_picture_takes_space_and_the_arrows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let at = h.read(|r| r.viewer.panes[0].pos);
    assert!(h.update(|r, cx| {
        r.viewer
            .hand_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                r.viewer.panes.focused(),
            )
            .key("right", cx)
    }));
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), at + 1);
    assert!(h.update(|r, cx| {
        r.viewer
            .hand_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                r.viewer.panes.focused(),
            )
            .key("left", cx)
    }));
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), at);
    let playing = h.read(|r| r.viewer.panes[0].playing());
    assert!(h.update(|r, cx| {
        r.viewer
            .hand_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                r.viewer.panes.focused(),
            )
            .key("space", cx)
    }));
    assert_ne!(h.read(|r| r.viewer.panes[0].playing()), playing);
    assert!(!h.update(|r, cx| {
        r.viewer
            .hand_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                r.viewer.panes.focused(),
            )
            .key("x", cx)
    }));
}

/// When a video stops playing with an error, the slideshow says so for its
/// interval and goes on to the next file.
#[gpui::test]
fn a_slideshow_goes_on_after_a_video_that_fails(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clip = h.read(|r| r.base.lib.sources()[0].path.join("trip/a_clip.mp4"));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&clip).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, i, cx);
        let p = &mut r.viewer.panes[0];
        assert!(p.play.video.is_some());
        p.state_mut().play.slideshow = true;
        p.state_mut().play.interval = Duration::from_secs(3600);
        let playing = p.generation;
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
            rosier_media::video::Msg::Failed,
            cx,
        );
    });
    let error = h.wait_for(|r| r.viewer.panes[0].notes.error.as_ref()?.name.clone());
    assert_eq!(error.as_deref(), Some("a_clip.mp4"));
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        assert!(!p.slide_due(), "the error stays for the interval");
        p.state_mut().play.interval = Duration::ZERO;
        r.tick(cx);
        assert_ne!(r.viewer.panes[0].current(), Some(i), "then the next file");
    });
}

/// A change made just before quitting is in the next session. The session was
/// written only on the timer, every second.
#[gpui::test]
fn the_last_change_before_quitting_is_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.set_split(2, cx));
    // No tick: straight to quitting.
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.base.ingest.is_loaded().then_some(())).is_some());
    assert_eq!(h.read(|r| r.viewer.panes.len()), 2);
}

#[gpui::test]
fn a_motion_photo_plays_its_motion_once_over_the_still(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/phone");
    std::fs::create_dir_all(&dir).unwrap();
    let mp4 = std::fs::read(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4")).unwrap();
    let path = dir.join("PXL_20240101_120000.MP.jpg");
    std::fs::write(&path, rosier_media::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    let path = path.canonicalize().unwrap();
    image::RgbImage::new(8, 8).save(dir.join("PXL_20240101_120001.jpg")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.wait_for(|r| {
        (r.base.lib.items_for(&crate::pane::PaneSource::Folder(dir.canonicalize().unwrap())).len() == 2).then_some(())
    });
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| r.viewer.panes[0].motion.has.then_some(())).is_some(), "found as a motion photo");
    assert!(h.wait_for(|r| r.viewer.panes[0].motion.frame.as_ref().map(|_| ())).is_some(), "its motion plays");
    // Once played, the still is back.
    assert!(
        h.wait_for(
            |r| (r.viewer.panes[0].motion.video.is_none() && r.viewer.panes[0].motion.frame.is_none()).then_some(())
        )
        .is_some()
    );
    assert!(h.read(|r| r.viewer.panes[0].screen.frame.is_some()));
    // A plain photo has none.
    h.keys("right");
    assert!(
        h.wait_for(
            |r| (r.viewer.panes[0].screen.shown.is_some() && r.viewer.panes[0].screen.shown != Some(i)).then_some(())
        )
        .is_some()
    );
    assert!(!h.read(|r| r.viewer.panes[0].motion.has));
}

/// The volume over the speaker keeps the controls up while it is open, and
/// the pointer moving on over the pane closes it.
#[gpui::test]
fn the_volume_closes_when_the_pointer_moves_on(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer.controls.set_volume(Some(0));
        r.viewer.controls.set_moved_at(Instant::now() - Duration::from_secs(60));
        cx.notify();
    });
    assert!(h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)), "the controls stay up under the open volume");
    h.cx.simulate_mouse_move(point(px(200.0), px(200.0)), None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.viewer.controls.volume()), None);
}

/// The bar and the × of picture in picture take no press while they are
/// faded out, where the window is moved.
#[gpui::test]
fn faded_out_pip_buttons_take_no_press(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let handle = h.read(|r| r.viewer.pip.window().unwrap());
    let mut pip = VisualTestContext::from_window(handle.into(), cx);
    pip.run_until_parked();
    let size = pip.update(|window, _| window.viewport_size());
    let shown = h.read(|r| r.viewer.panes[0].current());
    let mut presses = vec![point(size.width - px(22.0), px(22.0))];
    presses.extend((0..20).map(|k| point(size.width / 2.0 - px(100.0 - 10.0 * k as f32), size.height - px(28.0))));
    for at in presses {
        // The pointer has rested there until the bar went.
        pip.simulate_mouse_move(at, None, Modifiers::none());
        h.cx.update(|_, cx| {
            handle.update(cx, |pip, _, cx| {
                assert!(pip.hovered);
                pip.moved_at = Instant::now() - Duration::from_secs(60);
                cx.notify();
            })
        })
        .unwrap();
        pip.run_until_parked();
        pip.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        pip.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
        pip.run_until_parked();
        assert!(h.read(|r| r.viewer.pip.window().is_some()), "{at:?} closed it");
        assert_eq!(h.read(|r| (r.viewer.panes[0].current(), r.base.nav.screen())), (shown, Screen::Split), "{at:?}");
    }
}

/// LIVE on a motion photo is clear of the bar at the top right, and a press
/// on it plays the motion and nothing else.
#[gpui::test]
fn live_plays_the_motion_and_nothing_else(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let mp4 = std::fs::read(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4")).unwrap();
    let path = h.read(|r| r.base.lib.sources()[0].path.join("PXL_live.MP.jpg"));
    std::fs::write(&path, rosier_media::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].motion.has.then_some(())).is_some());
    let (x0, y0, w, _) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    // Down the right edge, where the chip is, until a press plays it.
    let mut played = false;
    for k in 0..14 {
        h.update(|r, cx| {
            r.viewer.panes[0].state_mut().motion.video = None;
            r.viewer.details.set_show_info(false);
            cx.notify();
        });
        let at = point(px(x0 + w - 40.0), px(top + y0 + 16.0 + 6.0 * k as f32));
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        press(&mut h, at, 1);
        let (motion, info) = h.read(|r| (r.viewer.panes[0].motion.video.is_some(), r.viewer.details.info_open()));
        assert!(!(motion && info), "{k}: LIVE is not the details button");
        played |= motion;
    }
    assert!(played, "LIVE can be pressed");
}

/// The speed menu of an upper pane of four stays below the bar at the top.
/// Its first row lay under the layout button, which opened over it.
#[gpui::test]
fn the_speed_menu_of_an_upper_pane_stays_below_the_top_bar(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(1280.0), px(764.0)));
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let movie = films.canonicalize().unwrap().join("movie.mkv");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&movie)).unwrap();
    h.update(|r, cx| {
        r.set_split(4, cx);
        r.play_in_pane(0, i, cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.viewer.controls.open_menu(0, PaneMenu::Speed);
        cx.notify();
    });
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    let pill = (w - 24.0).clamp(120.0, 840.0);
    let x = x0 + f32::midpoint(w, pill) - 48.0 - 40.0;
    // The top row, wherever the menu starts, scrolled to its beginning.
    let middle = point(px(x), px(top + y0 + ph / 2.0));
    h.cx.simulate_mouse_move(middle, None, Modifiers::none());
    wheel(&mut h, middle, 50.0, Modifiers::none());
    assert_eq!(h.read(|r| r.viewer.controls.menu()), Some((0, PaneMenu::Speed)));
    let row = (0..40).map(|k| 4.0 + 6.0 * k as f32).find(|y| {
        let at = point(px(x), px(top + y0 + y));
        if to_board(at) {
            return false;
        }
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        h.settle();
        assert!(
            !h.read(|r| r.viewer.controls.layouts && r.viewer.controls.menu().is_some() && *y > 56.0),
            "the layout over the speeds"
        );
        h.update(|r, cx| {
            r.viewer.controls.layouts = false;
            r.viewer.controls.open_menu(0, PaneMenu::Speed);
            cx.notify();
        });
        press(&mut h, at, 1);
        h.read(|r| r.viewer.panes[0].play.speed == 0.25)
    });
    assert!(row.is_some(), "0.25x can be picked");
}

/// The picture-in-picture window closes with the key that opened it and
/// with Esc, pressed in it (#319).
#[gpui::test]
fn p_and_esc_close_picture_in_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    for key in ["p", "escape"] {
        h.update(|r, cx| r.toggle_pip(cx));
        let handle = h.wait_for(|r| r.viewer.pip.window()).expect("it opens");
        let mut pip = VisualTestContext::from_window(handle.into(), cx);
        pip.run_until_parked();
        pip.simulate_keystrokes("space right");
        assert!(h.read(|r| r.viewer.pip.window().is_some()), "its other keys keep it open");
        pip.simulate_keystrokes(key);
        h.settle();
        assert!(h.wait_for(|r| r.viewer.pip.window().is_none().then_some(())).is_some(), "{key} closes it");
    }
}

/// A video that was away comes back where it was, in its first seconds too,
/// which are not noted.
#[gpui::test]
fn a_video_comes_back_where_it_was(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("video-aside");
    let src = library(&dir.0);
    let film = src.join("films/long.webm");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/screens/replaced/long.webm"), &film).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "img_0.jpg");
    let i = h.read(|r| r.base.lib.entries().named("long.webm")).unwrap();
    h.keys("2");
    h.update(|r, cx| r.play_in_pane(1, i, cx));
    assert!(h.wait_frame(1));
    h.keys("space tab");
    h.update(|r, _| {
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
            .seek_by(6.0);
    });
    let at = |r: &Rosier| r.viewer.panes[1].play.video.as_ref().map(|v| v.status().0).filter(|&t| t > 5.0);
    let was = h.wait_for(at).expect("six seconds on");
    h.keys("1 2");
    let now = h.wait_for(at).expect("not from the start");
    assert!((now - was).abs() < 1.5, "{was} s before, {now} s now");
    assert!(h.read(|r| r.viewer.panes[1].play.paused));
}

/// A video put away again before mpv has read the file still comes back where
/// it was.
#[gpui::test]
fn a_video_put_away_twice_keeps_its_place(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("video-twice");
    let src = library(&dir.0);
    let film = src.join("films/long.webm");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/screens/replaced/long.webm"), &film).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "img_0.jpg");
    let i = h.read(|r| r.base.lib.entries().named("long.webm")).unwrap();
    h.keys("2");
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.play_in_pane(1, i, cx);
    });
    assert!(h.wait_frame(1));
    h.keys("space tab");
    h.update(|r, _| {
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
            .seek_by(30.0);
    });
    let at = |r: &Rosier| r.viewer.panes[1].play.video.as_ref().map(|v| v.status().0).filter(|&t| t > 5.0);
    let was = h.wait_for(at).unwrap();
    h.update(|r, cx| {
        for n in [1, 2, 1, 2] {
            r.set_split(n, cx);
        }
    });
    let now = h.wait_for(at).expect("not from the start");
    assert!((now - was).abs() < 1.5, "{was} s before, {now} s now");
    // Sent back by the user before it is there, it is to come back there.
    let back = h.update(|r, cx| {
        r.set_split(1, cx);
        r.set_split(2, cx);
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
            .seek_by(-10.0);
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.viewer.panes[1].reading.back_at.as_ref().map(|b| b.at)
    });
    assert!(back.is_some_and(|at| (at - (was - 10.0)).abs() < 1.5), "{was} s less 10, {back:?}");
}

#[gpui::test]
fn picture_in_picture_opens_and_closes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("p");
    assert!(h.read(|r| r.viewer.pip.window().is_none()), "nothing playing: no PiP");
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    assert!(h.read(|r| r.viewer.pip.window().is_some()));
    // With PiP open, the library stays up and picks go to the PiP panes.
    h.update(|r, cx| r.screens().show_library_for_pip(cx));
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    h.keys("right enter");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), h.read(|r| r.browser.tiles.selected()));
    h.keys("p");
    assert!(h.read(|r| r.viewer.pip.window().is_none()));
}

/// When picture in picture is opened from the library after a restart, before
/// the player was shown, the panes the session restored load for it, instead of
/// a black window.
#[gpui::test]
fn pip_opened_from_a_restored_library_shows_the_panes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.screens().browse(None, cx));
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].source.as_ref().map(|_| ())).is_some(), "the pane is restored");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    h.keys("p");
    assert!(h.wait_for(|r| r.viewer.pip.window().map(|_| ())).is_some(), "picture in picture opens");
    assert!(h.wait_frame(0), "its pane shows its picture");
}

/// A pane the main window has not laid out (picture in picture opened from
/// the library) still lets each new frame go up once the one before is
/// drawn in picture in picture.
#[gpui::test]
fn pip_draws_frames_of_a_pane_never_laid_out(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let pip = h.read(|r| r.viewer.pip.window().unwrap());
    h.update(|r, cx| r.screens().show_library_for_pip(cx));
    h.settle();
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().view.rect = (0.0, 0.0, 1.0, 1.0);
        let generation = r.viewer.panes[0].generation;
        r.viewer.panes[0].state_mut().screen.shown_gen = generation;
        r.viewer.panes[0].state_mut().screen.next_frame.shown();
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            video_frame(4),
            cx
        ));
        assert!(r.viewer.panes[0].screen.next_frame.waiting().is_some());
    });
    for _ in 0..3 {
        h.cx.update(|_, cx| pip.update(cx, |_, window, _| window.refresh()).unwrap());
        h.settle();
        h.update(|r, _| r.viewer.panes[0].state_mut().view.rect = (0.0, 0.0, 1.0, 1.0));
    }
    assert!(h.read(|r| r.viewer.panes[0].screen.next_frame.waiting().is_none()), "the frame that waited went up");
}

#[gpui::test]
fn regression_frame_waiting_while_only_pip_draws_goes_up(cx: &mut TestAppContext) {
    // The library in the main window and the video in PiP: only PiP draws
    // the pane. A frame that waited for the one before to be drawn went up
    // only from the main window's drawing, so a paused video in PiP stayed
    // a frame behind for good.
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let pip = h.read(|r| r.viewer.pip.window().unwrap());
    h.update(|r, cx| r.screens().show_library_for_pip(cx));
    h.settle();
    h.update(|r, cx| {
        let generation = r.viewer.panes[0].generation;
        r.viewer.panes[0].state_mut().screen.shown_gen = generation;
        r.viewer.panes[0].state_mut().screen.next_frame.shown();
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            video_frame(4),
            cx
        ));
        assert!(
            r.viewer.panes[0].screen.next_frame.waiting().is_some(),
            "the frame before is not drawn: this one waits"
        );
    });
    for _ in 0..3 {
        h.cx.update(|_, cx| pip.update(cx, |_, window, _| window.refresh()).unwrap());
        h.settle();
    }
    assert!(
        h.read(|r| r.viewer.panes[0].screen.next_frame.may_show()
            || r.viewer.panes[0].screen.next_frame.waiting().is_none()),
        "PiP drew the pane"
    );
    assert!(h.read(|r| r.viewer.panes[0].screen.next_frame.waiting().is_none()), "the frame that waited went up");
    assert_eq!(h.read(|r| r.viewer.panes[0].screen.frame.as_ref().map(|f| i32::from(f.size(0).width))), Some(4));
}

/// With the main window minimized a video goes on in picture in picture. Its frames go as
/// that window draws the next ones, not five seconds later.
#[gpui::test]
fn frames_go_while_only_pip_draws(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let pip = h.read(|r| r.viewer.pip.window().unwrap());
    let put_up = |h: &mut Harness, asleep: bool| {
        h.update(|r, cx| {
            crate::render_images::MINIMIZED.set(asleep);
            let generation = r.viewer.panes[0].generation;
            r.viewer.panes[0].state_mut().screen.shown_gen = generation;
            r.viewer.panes[0].screen.next_frame.was_drawn();
            assert!(r.viewer.on_video(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                generation,
                video_frame(4),
                cx
            ));
            let frame = r.viewer.panes[0].screen.frame.as_ref().unwrap();
            // As a window does with it.
            drop(frame.draw());
            frame.watch()
        })
    };
    let first = put_up(&mut h, false);
    put_up(&mut h, false);
    h.settle();
    let frames = |h: &mut Harness| {
        for _ in 0..2 {
            h.cx.update(|_, cx| pip.update(cx, |_, window, cx| window.simulate_next_frame(cx)).unwrap());
        }
    };
    frames(&mut h);
    assert!(first.upgrade().is_some(), "the main window was drawn a moment ago");
    let second = put_up(&mut h, true);
    put_up(&mut h, true);
    h.settle();
    frames(&mut h);
    crate::render_images::MINIMIZED.set(false);
    assert!(second.upgrade().is_none(), "kept for a window that is not drawn");
}

/// The A-B button puts a loop over the whole video, with A and B marks on the
/// seek bar. Dragged in, they set the loop's ends (kept apart and inside the
/// video), and the button again takes the loop away.
#[gpui::test]
fn the_ab_button_puts_marks_to_drag_then_takes_them_away(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clips = clips.canonicalize().unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), clips.join("a.webm")).unwrap();
    h.update(|r, cx| r.folders_picked(Vec::new(), r.base.record.private().origin(), cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(clips.clone()), cx));
    h.keys("enter");
    let dur = h.wait_for(|r| Some(r.viewer.panes[0].play.video.as_ref()?.status().1).filter(|&d| d > 0.0)).unwrap();
    let note = |h: &mut Harness| h.read(|r| r.viewer.note_over(0)).unwrap_or_default();
    // The whole video, by the longer of mpv's length and the one last
    // noted: a seek to the end, clamped to the latter, is not past B.
    let whole = |r: &Rosier| {
        Some((0.0, r.viewer.panes[0].play.time.1.max(r.viewer.panes[0].play.video.as_ref().unwrap().status().1)))
    };
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab), h.read(whole), "over the whole video");
    assert_eq!(note(&mut h), "Drag A and B on the seek bar to set the loop");
    // A dragged in to a quarter, B to three quarters.
    h.update(|r, cx| {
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
                0,
            )
            .drag_ab(false, 0.25, cx);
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
                0,
            )
            .drag_ab(true, 0.75, cx);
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
                0,
            )
            .ab_dropped(cx);
    });
    let (a, b) = h.read(|r| r.viewer.panes[0].play.ab).unwrap();
    assert!((a - dur * 0.25).abs() < 0.01 && (b - dur * 0.75).abs() < 0.01, "{a:?} {b:?}");
    assert!(note(&mut h).starts_with("Loop 0:00 to "));
    // B dragged past A stops short of it.
    h.update(|r, cx| {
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
                0,
            )
            .drag_ab(true, 0.0, cx);
    });
    let (a, b) = h.read(|r| r.viewer.panes[0].play.ab).unwrap();
    assert!((b - a - crate::pane::AB_MIN).abs() < 1e-9 || b >= dur);
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    assert_eq!((h.read(|r| r.viewer.panes[0].play.ab), note(&mut h)), (None, "Loop off".to_string()));
    // The marks stay, to be dragged with the loop off too. At the ends of the
    // video they go once the loop has been on and off.
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab_marks()), Some((a, b)));
    h.update(|r, cx| {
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
                0,
            )
            .drag_ab(false, 0.0, cx);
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
                0,
            )
            .drag_ab(true, 1.0, cx);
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
                0,
            )
            .ab_dropped(cx);
    });
    assert_eq!(h.read(|r| (r.viewer.panes[0].play.ab, r.viewer.panes[0].play.ab_marks())), (None, h.read(whole)));
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab_marks()), None);
    // A seek before A keeps the loop (playback comes to it); one past B,
    // where mpv would play on to the end, ends it.
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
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
                0,
            )
            .drag_ab(false, 0.25, cx);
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
                0,
            )
            .drag_ab(true, 0.5, cx);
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
                0,
            )
            .ab_dropped(cx);
        r.tick(cx);
    });
    h.update(|r, _| {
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
                0,
            )
            .seek(0.1);
    });
    assert!(h.read(|r| r.viewer.panes[0].play.ab).is_some(), "kept before A");
    h.update(|r, _| {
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
                0,
            )
            .seek(0.9);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab), None, "ended past B");
    // On again between the same marks, from A.
    let (a, b) = h.read(|r| r.viewer.panes[0].play.ab_marks()).unwrap();
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab), Some((a, b)));
    assert!(note(&mut h).starts_with("Loop 0:00 to "));
    h.update(|r, cx| {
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
                0,
            )
            .drag_ab(false, 0.0, cx);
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
                0,
            )
            .drag_ab(true, 1.0, cx);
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
                0,
            )
            .ab_dropped(cx);
    });
    h.update(|r, _| {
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
                0,
            )
            .seek_by(dur);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab), h.read(whole), "the end is not past a B at the end");
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    // A loop on, then another item: none.
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    h.update(|r, cx| {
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
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab), None);
}

/// The A-B loop of a video is there again, off, when the video is opened again
/// and after a restart. One set in private mode is not.
#[gpui::test]
fn a_video_keeps_its_ab_loop(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clip = clips.canonicalize().unwrap().join("a.webm");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &clip).unwrap();
    // Written long ago, as rosier follows a new one that may still be recording.
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    let age = |clip: &Path| {
        std::fs::File::options().write(true).open(clip).unwrap().set_modified(long_ago).unwrap();
    };
    age(&clip);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    fn open(h: &mut Harness, clip: &Path) -> f64 {
        let i = h.wait_for(|r| r.base.lib.find(clip)).unwrap();
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        h.wait_for(|r| Some(r.viewer.panes[0].play.video.as_ref()?.status().1).filter(|&d| d > 0.0)).unwrap()
    }
    let state = |r: &Rosier| (r.viewer.panes[0].play.ab, r.viewer.panes[0].play.ab_marks());
    let set = |h: &mut Harness, a: f64, b: f64| {
        h.update(|r, cx| {
            if r.viewer.panes[0].play.ab.is_none() {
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
                        0,
                    )
                    .toggle_ab(cx);
            }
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
                    0,
                )
                .drag_ab(false, a, cx);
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
                    0,
                )
                .drag_ab(true, b, cx);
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
                    0,
                )
                .ab_dropped(cx);
        });
    };
    open(&mut h, &clip);
    set(&mut h, 0.25, 0.75);
    let marks = h.read(|r| r.viewer.panes[0].play.ab);
    assert!(marks.is_some());
    // Another file, and back.
    h.update(|r, cx| r.play_in_pane(0, nr(0), cx));
    open(&mut h, &clip);
    assert_eq!(h.read(state), (None, marks));
    let mut h = h.restart(cx);
    open(&mut h, &clip);
    assert_eq!(h.read(state), (None, marks), "after a restart");
    // On and off again: the same loop.
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    assert_eq!(h.read(state), (marks, marks));
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    // In private mode the one kept before stays as it was.
    h.update(|r, cx| r.toggle_private(cx));
    open(&mut h, &clip);
    set(&mut h, 0.0, 0.5);
    let id = h.read(|r| r.base.lib.entries()[r.base.lib.find(&clip).unwrap()].id);
    assert_eq!(h.read(|r| r.base.lib.loops().get(&id).copied()), marks);
    h.update(|r, cx| r.toggle_private(cx));
    // Nor is one dragged there in a pane from before, once back in public.
    open(&mut h, &clip);
    h.update(|r, cx| r.toggle_private(cx));
    set(&mut h, 0.0, 0.6);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    assert_eq!(h.read(|r| r.base.lib.loops().get(&id).copied()), marks);
    // Written over, its marks go from the pane that still plays the old one. They do too when a
    // read shows the new file before the scan that found it ends.
    for read_first in [false, true] {
        open(&mut h, &clip);
        assert_eq!(h.read(state), (None, marks));
        // At its end the pane would open the new file by itself.
        h.update(|r, _| r.viewer.panes[0].play_pause());
        let mut other = std::fs::read(&clip).unwrap();
        *other.last_mut().unwrap() ^= 1;
        other.push(0);
        let size = other.len() as u64;
        std::fs::write(&clip, other).unwrap();
        age(&clip);
        let (go_on, gate) = async_channel::bounded::<()>(1);
        let before = probe::at_gate("folders").0;
        h.update(|r, cx| {
            probe::close_gate("folders", gate);
            r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
        });
        assert!(h.wait_for(|_| (probe::at_gate("folders").0 > before).then_some(())).is_some());
        if read_first {
            h.update(|r, cx| r.load_library(Vec::new(), cx));
            let new = |r: &Rosier| r.base.lib.find(&clip).is_some_and(|i| r.base.lib.entries()[i].size == size);
            assert!(h.wait_for(|r| new(r).then_some(())).is_some());
        }
        drop(go_on);
        assert!(
            h.wait_for(|r| r.viewer.panes[0].play.ab_marks().is_none().then_some(())).is_some(),
            "read first: {read_first}"
        );
        open(&mut h, &clip);
        set(&mut h, 0.25, 0.75);
        // The mark is off again, as before.
        h.update(|r, cx| {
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
                    0,
                )
                .toggle_ab(cx);
        });
    }
    // Dragged back to the ends of the video, there is none.
    open(&mut h, &clip);
    set(&mut h, 0.0, 1.0);
    assert!(h.read(|r| r.base.lib.loops().is_empty()));
    let mut h = h.restart(cx);
    open(&mut h, &clip);
    assert_eq!(h.read(state), (None, None));
}

#[gpui::test]
fn b_dropped_before_the_playhead_takes_it_back_into_the_loop(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clips = clips.canonicalize().unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), clips.join("a.webm")).unwrap();
    h.update(|r, cx| r.folders_picked(Vec::new(), r.base.record.private().origin(), cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(clips.clone()), cx));
    h.keys("enter");
    let dur = h.wait_for(|r| Some(r.viewer.panes[0].play.video.as_ref()?.status().1).filter(|&d| d > 0.0)).unwrap();
    h.update(|r, cx| {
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
                0,
            )
            .toggle_ab(cx);
    });
    // Paused at 80%, B dragged to half: mpv loops only when playback
    // crosses B, so from past it the video would play on to its end.
    let late = dur * 0.8;
    h.wait_for(|r| {
        let v = r.viewer.panes[0].play.video.as_ref()?;
        v.set_paused(true);
        v.seek_to(late);
        ((v.status().0 - late).abs() < 0.05).then_some(())
    })
    .unwrap();
    h.update(|r, cx| {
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
                0,
            )
            .drag_ab(true, 0.5, cx);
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
                0,
            )
            .ab_dropped(cx);
    });
    let (a, b) = h.read(|r| r.viewer.panes[0].play.ab).unwrap();
    h.wait_for(|r| {
        let t = r.viewer.panes[0].play.video.as_ref()?.status().0;
        (t >= a - 0.05 && t <= b + 0.05).then_some(())
    })
    .unwrap_or_else(|| panic!("the playhead stays past B ({a}..{b})"));
}

/// A video that ends while its seek bar is held lets go of it.
///
/// The next one took over the drag, and a menu no longer closed when the
/// pointer moved away. The bar is no longer drawn, so the button let go is
/// never heard there.
#[gpui::test]
fn a_video_ending_under_a_held_seek_bar_lets_go_of_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let generation = h.read(|r| r.viewer.panes[0].generation);
    h.update(|r, cx| {
        r.viewer.controls.set_slider(Some(crate::viewer::Slider::Seek(0)));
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
            generation,
            rosier_media::video::Msg::Ended,
            cx,
        );
    });
    assert_eq!(h.read(|r| r.viewer.controls.slider()), None);
}

#[gpui::test]
fn video_plays_seeks_and_moves_on(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clips = clips.canonicalize().unwrap();
    let fixture = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
    for n in ["a.webm", "b.webm"] {
        std::fs::copy(&fixture, clips.join(n)).unwrap();
    }
    // Rescan picks up the clips; their tiles get a frame as thumbnail.
    h.update(|r, cx| r.folders_picked(Vec::new(), r.base.record.private().origin(), cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(clips.clone()), cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 2);
    for _ in 0..200 {
        h.settle();
        if h.read(|r| r.browser.tiles.shown().iter().all(|&i| r.base.pictures.grid().get(i).is_some())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.read(|r| r.browser.tiles.shown().iter().all(|&i| r.base.pictures.grid().get(i).is_some())));
    // Paused at once: the clip lasts a second, and played to its end it
    // moves on to the next by itself, which Page Down below then undid
    // (under coverage on CI it ended before the key came).
    h.cx.simulate_keystrokes("enter");
    h.update(|r, _| r.viewer.panes[0].play_pause());
    assert!(h.read(|r| r.viewer.panes[0].play.video.is_some() && r.viewer.panes[0].play.paused));
    // The shortcut sheet adds a video's keys.
    let titles = h.read(|r| r.help_groups().into_iter().filter_map(|(t, _)| t).collect::<Vec<_>>());
    assert!(titles.contains(&"help.video") && titles.contains(&"help.sound"), "{titles:?}");
    // No key listed twice with two meanings (Page Up/Down are chapters,
    // Up/Down the volume): the picture-only rows are left out.
    let labels: Vec<(Vec<&str>, &str)> =
        h.read(|r| r.help_groups().into_iter().flat_map(|(_, rows)| rows).map(|(k, l)| (k.to_vec(), l)).collect());
    for keys in [vec!["PgUp", "PgDn"], vec!["↑", "↓"]] {
        let meanings: Vec<&str> = labels.iter().filter(|(k, _)| *k == keys).map(|(_, l)| *l).collect();
        assert_eq!(meanings.len(), 1, "{keys:?}: {meanings:?}");
    }
    let meaning = |keys: &[&str]| labels.iter().find(|(k, _)| k == keys).map(|(_, l)| *l);
    assert_eq!(meaning(&["PgUp", "PgDn"]), Some("help.chapter"));
    assert_eq!(meaning(&["↑", "↓"]), Some("help.volume"));
    assert!(!labels.iter().any(|(_, l)| matches!(*l, "help.firstlast" | "help.zoom" | "help.zoomreset")));
    // Before mpv has read the clip, whether it has chapters is not known:
    // Page Down neither skips its chapters nor leaves it.
    let clip_a = h.read(|r| r.viewer.panes[0].current());
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), clip_a);
    // The duration comes from mpv once it has read the clip, on a tick.
    let read = |h: &mut Harness| {
        assert!(h.wait_frame(0));
        for _ in 0..200 {
            h.update(|r, cx| r.tick(cx));
            if h.read(|r| r.viewer.panes[0].play.time.1 > 0.0) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    assert!(read(&mut h), "duration is read from mpv");
    // Read, and without chapters: the next and previous file.
    h.keys("pagedown");
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), clip_a);
    assert!(read(&mut h));
    h.keys("pageup");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), clip_a);
    assert!(read(&mut h));
    h.cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::none());
    h.keys("] [ space space up");
    h.update(|r, _| {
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
                0,
            )
            .seek(0.5);
    });
    // Speed: faster, back to normal, slower; it stays for the next clip.
    h.keys("> > backspace <");
    assert_eq!(h.read(|r| r.viewer.panes[0].play.speed), 0.75);
    // Frame steps pause on the frame.
    h.keys(". . ,");
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
    h.keys("backspace space");
    assert!(h.read(|r| !r.viewer.panes[0].play.paused && r.viewer.panes[0].play.speed == 1.0));
    // In a slideshow the clip plays once, then the next one starts.
    h.keys("s");
    let first = h.read(|r| r.viewer.panes[0].current());
    // Up to 30 s, as `wait_for` waits: under coverage on a 4-core runner,
    // 300 rounds of 20 ms can run out before the clip does.
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        h.settle();
        // The app ticks on a timer the test clock does not run. A late
        // frame step that paused mpv is undone on the tick.
        h.update(|r, cx| r.tick(cx));
        if h.read(|r| r.viewer.panes[0].current()) != first {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), first);
}

#[gpui::test]
fn every_pane_keeps_its_sound_until_muted(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let a = h.read(|r| r.base.lib.find(&src.join("trip/img_1.jpg")).unwrap());
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, a, cx);
    });
    // Moving focus does not silence the other pane.
    h.keys("tab");
    assert_eq!(h.read(|r| (r.viewer.panes[0].play.muted, r.viewer.panes[1].play.muted)), (false, false));
    // M mutes the focused pane only, and again lets it be heard.
    let f = h.read(|r| r.viewer.panes.focused());
    h.keys("m");
    assert!(h.read(|r| r.viewer.panes[f].play.muted && !r.viewer.panes[1 - f].play.muted));
    h.keys("m");
    assert!(!h.read(|r| r.viewer.panes[f].play.muted));
}

/// The lengths of many videos are read several at a time, saved in
/// batches, and still known after a restart without reading them again.
#[gpui::test]
fn video_lengths_are_read_together_and_kept(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let films = films.canonicalize().unwrap();
    let movies: Vec<PathBuf> = (0..7).map(|k| films.join(format!("clip_{k}.mkv"))).collect();
    for m in &movies {
        std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv"), m).unwrap();
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let all = |r: &Rosier| movies.iter().all(|m| r.base.lib.find(m).is_some_and(|i| r.base.lib.duration(i).is_some()));
    assert!(h.wait_for(|r| all(r).then_some(())).is_some(), "every length is read");
    assert!(h.wait_for(|r| (!r.base.ingest.reads("video lengths")).then_some(())).is_some());
    let mut h = h.restart(cx);
    assert!(h.read(|r| r.base.lib.unread(crate::library::Unread::Length).is_empty()), "kept in the database");
    assert!(h.read(all));
}

/// A video copied over by another of the same name keeps neither the old
/// one's length nor where the user stopped in it, nor its watch profile.
#[gpui::test]
fn a_replaced_video_forgets_the_old_ones_length_and_place(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let clip = root.join("clip.webm");
    let screens = rosier_media::test_dir::from_root("tests/screens");
    std::fs::copy(screens.join("replaced/long.webm"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&clip)).expect("found");
    let id = h.read(|r| r.base.lib.entries()[i].id);
    h.update(|r, _| {
        r.base
            .lib
            .watch_mut()
            .insert(id, crate::db::Watch { duration: Some(60.0), position: 30.0, at: 1, ..Default::default() });
        r.base.lib.heat_mut().insert(id, vec![1.0; 100]);
        let of = r.base.lib.entries()[r.base.lib.find_id(id).unwrap()].version();
        r.base.record.note_watched((id, of));
        r.base.record.note(r.base.lib.a_place(id, r.base.lib.watch()[&id]));
    });
    assert_eq!(h.read(|r| r.base.lib.resume_at(i)), Some(30.0));
    std::fs::copy(screens.join("library/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let gone = |r: &Rosier| r.base.lib.watch().get(&id).is_none_or(|w| w.position == 0.0 && w.duration != Some(60.0));
    assert!(h.wait_for(|r| gone(r).then_some(())).is_some(), "the old length and place are gone");
    let i = h.read(|r| r.base.lib.find(&clip).unwrap());
    assert_eq!(h.read(|r| r.base.lib.resume_at(i)), None, "it starts from the beginning");
    assert!(h.read(|r| !r.base.lib.heat().contains_key(&id)), "its watch profile too");
    assert!(
        h.read(|r| !r.base.record.saver().places().contains_key(&id) && !r.base.record.saver().watched().contains(&id)),
        "and nothing old is saved"
    );
    assert!(h.read(|r| r.base.lib.continue_entries().is_empty()), "nothing to continue");
}

#[gpui::test]
fn regression_chapter_jump_inside_the_ab_loop_keeps_it(cx: &mut TestAppContext) {
    // Chapters at 0, 10 and 20 s, a loop to 15 s, paused at 9.75 s: Page
    // Down goes to the chapter at 10 s, inside the loop. rosier guessed
    // the chapter playing from the time plus half a second, took the jump
    // for one to 20 s, and turned the loop off.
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
    let i = h.wait_for(|r| r.base.lib.find(&movie).filter(|&i| r.base.lib.duration(i).is_some())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    // Paused as the pane knows it too. rosier sets mpv from the pane again
    // (when the window is active again, say), so mpv alone would play on.
    h.update(|r, _| {
        r.viewer.panes[0].state_mut().play.paused = true;
        r.viewer.panes[0].play.video.as_ref().unwrap().set_paused(true);
    });
    let duration = h.read(|r| r.viewer.panes[0].play.time.1);
    assert!((duration - 30.0).abs() < 1.0, "{duration}");
    h.update(|r, _| {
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
                0,
            )
            .seek(9.75 / duration);
    });
    // Wait on where mpv itself stands, paused. The pane's time says 9.75 as
    // soon as the seek is asked for, and on a slow runner mpv may land later.
    let mut pos = 0.0;
    for _ in 0..500 {
        h.update(|r, cx| r.tick(cx));
        pos = h.read(|r| r.viewer.panes[0].play.video.as_ref().unwrap().status().0);
        if (pos - 9.75).abs() < 0.1 && h.read(|r| r.viewer.panes[0].play.video.as_ref().unwrap().is_paused()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!((pos - 9.75).abs() < 0.1, "paused at {pos}");
    assert!(h.read(|r| r.viewer.panes[0].play.video.as_ref().unwrap().is_paused()), "mpv is paused");
    h.update(|r, _| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().play.ab = Some((0.0, 15.0));
        p.play.video.as_ref().unwrap().set_ab(p.play.ab);
    });
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab), Some((0.0, 15.0)), "the loop stays");
}

/// A video taken off Continue watching stays off while it sits paused in a
/// pane. Private mode and quitting note the places of open videos, which
/// put its old place back. Played on, it is back on the list.
#[gpui::test]
fn a_video_taken_off_continue_watching_stays_off_while_paused(cx: &mut TestAppContext) {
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
    let i = h.wait_for(|r| r.base.lib.find(&movie).filter(|&i| r.base.lib.duration(i).is_some())).expect("indexed");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // To 0:15, asked again until the player has the length and goes there.
    let at = |h: &mut Harness| h.read(|r| r.viewer.panes[0].play.video.as_ref().map_or(0.0, |v| v.status().0));
    for _ in 0..200 {
        h.update(|r, cx| r.tick(cx));
        if at(&mut h) > 12.0 {
            break;
        }
        h.update(|r, _| {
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
                    0,
                )
                .seek(0.5);
        });
        std::thread::sleep(Duration::from_millis(20));
    }
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    let pos = at(&mut h);
    assert_eq!(h.read(|r| r.base.lib.continue_entries()), vec![i], "at {pos}");
    h.keys("space");

    h.update(|r, cx| r.marker().drop_from_continue(i, cx));
    assert!(h.read(|r| r.base.lib.continue_entries().is_empty()));
    h.update(|r, cx| r.tick(cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert!(h.read(|r| r.base.lib.continue_entries().is_empty()), "the paused place is not noted again");

    let paused = at(&mut h);
    h.keys("space");
    for _ in 0..100 {
        h.update(|r, cx| r.tick(cx));
        if at(&mut h) > paused + 2.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert_eq!(h.read(|r| r.base.lib.continue_entries()), vec![i], "played on, it is back");
}

/// A video seen to its end leaves Not finished. Its mark taken off while it
/// stands there, it stays off until the end is reached again. In private
/// mode nothing is marked.
#[gpui::test]
fn a_video_seen_to_its_end_is_finished_until_the_mark_is_taken_off(cx: &mut TestAppContext) {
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
    let i = h.wait_for(|r| r.base.lib.find(&movie).filter(|&i| r.base.lib.duration(i).is_some())).expect("indexed");
    h.update(|r, cx| r.set_scope(Scope::Unfinished, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), vec![i], "never opened, and no photo beside it");
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.keys("space");
    // Paused, to a part of its 30 seconds.
    let go = |h: &mut Harness, part: f64| {
        for _ in 0..200 {
            h.update(|r, _| {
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
                        0,
                    )
                    .seek(part);
            });
            std::thread::sleep(Duration::from_millis(20));
            h.update(|r, cx| r.tick(cx));
            if h.read(|r| (r.viewer.panes[0].play.time.0 - part * 30.0).abs() < 1.0) {
                return;
            }
        }
        panic!("never got to {part}");
    };
    go(&mut h, 0.98);
    assert!(!h.read(|r| r.base.lib.is_finished(i)), "private");
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    if !h.read(|r| r.viewer.panes[0].play.paused) {
        h.keys("space");
    }
    go(&mut h, 0.5);
    assert!(!h.read(|r| r.base.lib.is_finished(i)), "half way");
    let listed = probe::counted(Count::Recomputed);
    h.update(|r, _| assert!(!r.browser.save_watch(&mut r.base) && r.base.record.saver().places().is_empty()));
    assert_eq!(probe::counted(Count::Recomputed), listed, "a place in it changes nothing in the list");
    go(&mut h, 0.98);
    assert!(h.read(|r| r.base.lib.is_finished(i)));
    h.update(|r, _| r.browser.save_watch(&mut r.base));
    assert!(h.read(|r| r.browser.tiles.shown().is_empty()), "it left the list");

    h.update(|r, cx| r.marker().unfinish(i, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), vec![i], "back at once");
    h.update(|r, cx| r.tick(cx));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert!(!h.read(|r| r.base.lib.is_finished(i)), "it stands at its end still");
    go(&mut h, 0.5);
    go(&mut h, 0.98);
    assert!(h.read(|r| r.base.lib.is_finished(i)), "there again");
}

#[gpui::test]
fn videos_continue_where_they_stopped_and_switch_tracks(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let films = films.canonicalize().unwrap();
    let movie = films.join("movie.mkv");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    // The length is read in the background, for the tile.
    let i = h.wait_for(|r| r.base.lib.find(&movie).filter(|&i| r.base.lib.duration(i).is_some()));
    let i = i.expect("the length of the video is read");
    assert!((h.read(|r| r.base.lib.duration(i)).unwrap() - 30.0).abs() < 1.0);
    assert_eq!(h.read(|r| r.base.lib.continue_entries().len()), 0);

    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    // Two audio tracks and subtitles: both can be picked.
    let tracks = h.read(|r| r.viewer.panes[0].play.tracks.clone());
    assert_eq!(tracks.iter().filter(|t| t.kind == TrackKind::Audio).count(), 2);
    // Without a sound device (CI) mpv plays no audio track at all.
    let sound = tracks.iter().any(|t| t.kind == TrackKind::Audio && t.selected);
    let sub = tracks.iter().find(|t| t.kind == TrackKind::Sub).expect("the subtitles are listed").id;
    let commentary = tracks.iter().find(|t| t.title.as_deref() == Some("Commentary")).unwrap().id;
    h.update(|r, cx| {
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
                0,
            )
            .set_track(TrackKind::Audio, Some(commentary), cx);
    });
    h.update(|r, cx| {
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
                0,
            )
            .set_track(TrackKind::Sub, Some(sub), cx);
    });
    let picked =
        h.read(|r| r.viewer.panes[0].play.tracks.iter().filter(|t| t.selected).map(|t| t.id).collect::<Vec<_>>());
    assert!(picked.contains(&sub), "{picked:?}");
    assert!(!sound || picked.contains(&commentary), "{picked:?}");
    h.update(|r, cx| {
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
                0,
            )
            .set_track(TrackKind::Sub, None, cx);
    });
    assert!(h.read(|r| !r.viewer.panes[0].play.tracks.iter().any(|t| t.kind == TrackKind::Sub && t.selected)));
    h.keys("c");
    assert!(
        h.read(|r| r.viewer.panes[0].play.tracks.iter().any(|t| t.kind == TrackKind::Sub && t.selected)),
        "C turns them on"
    );
    // What a key did shows in a note.
    let note = |r: &Rosier| r.viewer.note_over(0).unwrap_or_default();
    let sub_name = h.read(|r| {
        r.viewer.panes[0]
            .play
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Sub && t.selected)
            .map(crate::viewer::ui::menus::track_label)
    });
    assert_eq!(h.read(note), format!("{}: {}", crate::i18n::t("tracks.subs"), sub_name.unwrap()));
    // Up and Down move a video's volume in steps of 5.
    let volume = h.read(|r| r.viewer.panes[0].play.volume);
    h.keys("up up down");
    assert_eq!(h.read(|r| r.viewer.panes[0].play.volume), (volume + 5.0).min(100.0));
    assert_eq!(h.read(note), crate::i18n::tf("note.volume", &[("n", format!("{:.0}", (volume + 5.0).min(100.0)))]));
    h.keys(">");
    assert_eq!(h.read(note), "1.25×");
    h.keys("backspace m");
    assert_eq!(h.read(note), crate::i18n::t("note.muted"));
    h.keys("m");

    // Chapters: notches on the seek bar, and PgDn jumps to the next one.
    let chapters = h.read(|r| r.viewer.panes[0].play.chapters.clone());
    assert_eq!(chapters.iter().map(|t| t.round()).collect::<Vec<_>>(), vec![0.0, 10.0, 20.0]);
    h.keys("pagedown");
    assert_eq!(h.read(note), crate::i18n::tf("note.chapter", &[("n", "2".into()), ("total", "3".into())]));
    let mut pos = 0.0;
    for _ in 0..100 {
        h.update(|r, cx| r.tick(cx));
        pos = h.read(|r| r.viewer.panes[0].play.time.0);
        if pos >= 9.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!((9.0..15.0).contains(&pos), "PgDn went to {pos}");

    // Over the seek bar, the frame under the pointer shows.
    h.update(|r, cx| {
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
                0,
            )
            .hover_seek(Some(0.75), cx);
    });
    let mut key = None;
    for _ in 0..200 {
        h.settle();
        key = h.read(|r| r.viewer.panes[0].play.seek_preview.image.as_ref().map(|(k, _)| *k));
        if key.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(matches!(key, Some((_, 22 | 23))), "the frame at 0:22 of 0:30, got {key:?}");
    h.update(|r, cx| {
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
                0,
            )
            .hover_seek(None, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].play.seek_preview.at), None);

    // Stop half way: the video is listed to continue, and starts there.
    h.update(|r, _| {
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
                0,
            )
            .seek(0.5);
    });
    let mut pos = 0.0;
    for _ in 0..100 {
        h.update(|r, cx| r.tick(cx));
        pos = h.read(|r| r.viewer.panes[0].play.time.0);
        if pos > 12.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(pos > 12.0, "seeked to {pos}");
    assert_eq!(h.read(|r| r.base.lib.continue_entries()), vec![i]);
    assert!(h.read(|r| r.base.lib.progress(i)).is_some_and(|f| f > 0.3 && f < 0.7));
    // On to 0:18 and straight back to the library, before a tick notes it
    // or the timer (every 5 s) saves it: the place is taken and saved on
    // the way out.
    let mpv_at = |h: &mut Harness| h.read(|r| r.viewer.panes[0].play.video.as_ref().map_or(0.0, |v| v.status().0));
    h.update(|r, _| {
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
                0,
            )
            .seek(0.6);
    });
    for _ in 0..100 {
        if mpv_at(&mut h) > 16.5 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(mpv_at(&mut h) > 16.5);
    assert!(h.read(|r| r.base.lib.resume_at(i)).is_some_and(|p| p < 16.5), "not noted yet");
    h.keys("escape");
    h.settle();

    let mut h = h.restart(cx);
    let i = h.read(|r| r.base.lib.find(&movie)).unwrap();
    assert!(h.read(|r| r.base.lib.resume_at(i)).is_some_and(|p| p > 16.5), "kept across a restart");
    h.update(|r, cx| r.set_scope(Scope::Continue, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), vec![i]);
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.viewer.panes[0].play.time.0) > 16.5, "starts where it stopped");

    // The window closing with the player open (from the system, before
    // the app quits) saves the place too.
    h.update(|r, _| {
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
                0,
            )
            .seek(0.4);
    });
    for _ in 0..100 {
        if mpv_at(&mut h) > 11.0 && mpv_at(&mut h) < 15.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut h = h.restart(cx);
    let i = h.read(|r| r.base.lib.find(&movie)).unwrap();
    assert!(h.read(|r| r.base.lib.resume_at(i)).is_some_and(|p| p > 11.0 && p < 15.0), "saved as the window closed");
}

#[gpui::test]
fn video_tiles_play_while_the_pointer_rests_on_them(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clip = clips.canonicalize().unwrap().join("a.webm");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&clip));
    let i = i.unwrap();
    // A picture tile does nothing.
    let pic = h.read(|r| r.base.lib.entries().iter().position(|e| e.kind == rosier_media::media::Kind::Image)).unwrap();
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(nr(pic)),
            (96, 96),
            cx,
        );
    });
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    h.settle();
    assert!(h.read(|r| r.browser.pointed().play.is_none()));
    // A video starts only after the pointer rested on it.
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(i),
            (96, 96),
            cx,
        );
    });
    assert!(h.read(|r| r.browser.pointed().play.is_none()), "not at once");
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    let mut frame = false;
    for _ in 0..200 {
        h.settle();
        frame = h.read(|r| r.browser.pointed().play.as_ref().is_some_and(|tp| tp.entry == i && tp.frame.is_some()));
        if frame {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(frame, "the tile shows the playing video");
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            None,
            (0, 0),
            cx,
        );
    });
    assert!(h.read(|r| r.browser.pointed().play.is_none()), "stops when the pointer leaves");
}

#[gpui::test]
fn a_speed_chosen_from_the_menu_plays_the_videos_after_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| {
        r.viewer.controls.open_menu(0, PaneMenu::Speed);
        r.viewer.panes[0].play_mut().set_speed(1.5);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].play.speed), 1.5);
    // The keys step from where the menu left it.
    h.update(|r, _| r.viewer.panes[0].play_mut().step_speed(1));
    assert_eq!(h.read(|r| r.viewer.panes[0].play.speed), 2.0);
    h.update(|r, _| r.viewer.panes[0].play_mut().step_speed(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].play.speed), 1.0);
}

#[gpui::test]
fn regression_frame_before_the_last_was_drawn_shows_once_it_is(cx: &mut TestAppContext) {
    // A paused VR180 video turned by a drag: mpv sends one frame for the
    // new view. When it came before the frame before it was drawn, it was
    // let go and the pane stayed on the old view for good.
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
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
        let generation = r.viewer.panes[0].generation;
        r.viewer.panes[0].screen.next_frame.was_drawn();
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            video_frame(4),
            cx
        ));
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            video_frame(6),
            cx
        ));
        let shown = |r: &Rosier| r.viewer.panes[0].screen.frame.as_ref().map(|f| i32::from(f.size(0).width));
        assert_eq!(shown(r), Some(4), "not drawn yet: the first frame stays");
        r.viewer.panes[0].screen.next_frame.was_drawn();
        r.viewer.panes.show_waiting_frame(generation, cx);
        assert_eq!(shown(r), Some(6), "drawn: the frame that waited goes up");
        assert!(r.viewer.panes[0].screen.next_frame.waiting().is_none());
    });
}

#[gpui::test]
fn regression_replaced_waiting_frame_is_freed_at_once(cx: &mut TestAppContext) {
    // A minimized player: nothing draws the pane, and every new frame
    // replaces the one that waited. That one never reached the renderer,
    // so it is freed at once, not held for the 5 s an uploaded image waits
    // (30 1080p frames a second held that long came to about 1 GiB).
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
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
        let generation = r.viewer.panes[0].generation;
        r.viewer.panes[0].screen.next_frame.was_drawn();
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            video_frame(4),
            cx
        ));
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            video_frame(6),
            cx
        ));
        let replaced = r.viewer.panes[0].screen.next_frame.waiting().unwrap().watch();
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            video_frame(8),
            cx
        ));
        assert!(replaced.upgrade().is_none(), "a frame that only waited is not kept");
        let stale = r.viewer.panes[0].screen.next_frame.waiting().unwrap().watch();
        r.viewer.panes[0].invalidate();
        let now = r.viewer.panes[0].generation;
        r.viewer.panes[0].screen.next_frame.was_drawn();
        r.viewer.panes.show_waiting_frame(now, cx);
        assert!(stale.upgrade().is_none(), "nor one for an item no longer shown");
    });
}

#[gpui::test]
fn regression_waiting_frame_never_shows_over_another_item(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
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
        let old = r.viewer.panes[0].generation;
        r.viewer.panes[0].screen.next_frame.was_drawn();
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            old,
            video_frame(4),
            cx
        ));
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            old,
            video_frame(6),
            cx
        ));
        r.viewer.panes[0].invalidate();
        let now = r.viewer.panes[0].generation;
        r.viewer.panes[0].screen.next_frame.was_drawn();
        r.viewer.panes.show_waiting_frame(now, cx);
        assert_eq!(r.viewer.panes[0].screen.frame.as_ref().map(|f| i32::from(f.size(0).width)), Some(4));
        assert!(r.viewer.panes[0].screen.next_frame.waiting().is_none(), "let go");
    });
}

#[gpui::test]
fn regression_failed_seek_preview_waits_for_pointer_movement(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        probe::close_gate("every seek", rx);
        r.base.lib.hold(vec![crate::library::tests::entry(1, "/missing.webm", rosier_media::media::Kind::Video, 1, 1)]);
        r.viewer.panes[0].state_mut().list.queue.items = vec![nr(0)];
        r.viewer.panes[0].state_mut().play.time = (0.0, 60.0);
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
                0,
            )
            .hover_seek(Some(0.5), cx);
    });
    tx.try_send(()).unwrap();
    assert!(
        h.wait_for(|r| (!r.viewer.panes[0].play.seek_preview.making.busy || probe::counted(Count::SeekRequests) > 1)
            .then_some(()))
            .is_some()
    );
    assert_eq!(probe::counted(Count::SeekRequests), 1);
    h.update(|r, cx| {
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
                0,
            )
            .hover_seek(Some(0.6), cx);
    });
    assert_eq!(probe::counted(Count::SeekRequests), 2);
}

#[gpui::test]
fn regression_closing_pip_in_library_pauses_video(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("pip-video");
    let src = dir.0.join("clips");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), src.join("a.webm")).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, cx| r.play_in_pane(0, nr(0), cx));
    assert!(h.wait_frame(0));
    h.keys("p");
    h.update(|r, cx| r.screens().show_library_for_pip(cx));
    let pip = h.read(|r| r.viewer.pip.window().unwrap());
    h.cx.update(|_, cx| pip.update(cx, |_, window, _| window.remove_window()).unwrap());
    h.settle();
    assert!(h.read(|r| r.viewer.pip.window().is_none()));
    assert!(h.read(|r| r.viewer.panes[0].play.video.as_ref().unwrap().is_paused()));
}

#[gpui::test]
fn regression_removed_video_restarts_and_rejects_old_progress(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    for favorites in [false, true] {
        let dir = TempDir::new("removed-video");
        let src = dir.0.join("clips");
        std::fs::create_dir_all(&src).unwrap();
        for name in ["a.webm", "b.webm"] {
            std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), src.join(name)).unwrap();
        }
        let src = src.canonicalize().unwrap();
        let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
        h.update(|r, cx| {
            if favorites {
                r.base.lib.toggle_favorite(nr(0));
                r.base.lib.toggle_favorite(nr(1));
                r.browser.list(Scope::Favorites, r.base.settings.features());
            }
            r.play_in_pane(0, nr(0), cx);
            // Paused at once: the clip lasts a second, and played to its
            // end it moves on to b by itself before a goes (under coverage
            // on CI).
            r.viewer.panes[0].play_pause();
        });
        assert!(h.wait_frame(0));
        h.update(|r, cx| {
            let old = r.viewer.panes[0].generation;
            assert!(r.viewer.panes[0].screen.shown.is_none());
            if favorites {
                r.marker().toggle_favorite(On::test(), nr(0), cx);
            } else {
                remove_from_library(r, &src.join("a.webm"), cx);
            }
            let b = r.base.lib.find(&src.join("b.webm")).unwrap();
            assert_eq!(r.viewer.panes[0].current(), Some(b));
            assert_ne!(r.viewer.panes[0].generation, old);
            assert!(r.viewer.panes[0].play.video.is_some());
            let position = r.base.lib.resume_at(b);
            let b_time = r.viewer.panes[0].play.time;
            assert!(!r.viewer.on_video(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                old,
                rosier_media::video::Msg::Ended,
                cx
            ));
            assert_eq!(r.base.lib.resume_at(b), position);
            assert_eq!(r.viewer.panes[0].play.time, b_time);
            assert_eq!(r.viewer.panes[0].current(), Some(b));
        });
    }
}

/// A video whose file goes while the library is on screen is followed by the
/// next one paused, so it does not start playing behind the library.
#[gpui::test]
fn a_video_replaced_behind_the_library_stays_paused(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("hidden-video");
    let src = dir.0.join("clips");
    std::fs::create_dir_all(&src).unwrap();
    for name in ["a.webm", "b.webm"] {
        std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), src.join(name)).unwrap();
    }
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    h.update(|r, cx| r.play_in_pane(0, nr(0), cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        remove_from_library(r, &src.join("a.webm"), cx);
        assert!(
            r.viewer.panes[0].play.video.as_ref().is_some_and(rosier_media::video::Video::is_paused),
            "paused behind the library"
        );
        r.go_split(cx);
        assert!(r.viewer.panes[0].play.video.as_ref().is_some_and(|v| !v.is_paused()), "plays once back in the player");
    });
}

/// A video written over while it plays (a new export under the same name) keeps
/// playing the old one. Where it is in that one is not recorded as the new
/// file's.
#[gpui::test]
fn regression_a_video_written_over_while_playing_records_nothing_for_the_new_file(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("rewritten-video");
    let src = dir.0.join("clips");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), src.join("a.webm")).unwrap();
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, cx| {
        r.play_in_pane(0, nr(0), cx);
        r.viewer.panes[0].play_pause();
    });
    assert!(h.wait_frame(0));
    // The file on disk is another one now (another size).
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().play.video_tail = None;
        let mut items = r.base.lib.entries().to_vec();
        items[0].size += 1;
        relist(r, items, cx);
        assert!(r.viewer.panes[0].play.video.is_some(), "the old one plays on");
        r.base.lib.heat_mut().clear();
        r.viewer.panes[0].play_pause();
    });
    // The clip lasts a second: what is played of it counts toward a watch
    // profile, which is the one record a clip this short gets.
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.read(|r| r.viewer.panes[0].play.time.0 < 0.5 && r.viewer.panes[0].play.video.is_some())
        && Instant::now() < deadline
    {
        h.update(|r, cx| r.tick(cx));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(h.read(|r| r.viewer.panes[0].play.time.0 > 0.0), "it played");
    let id = h.read(|r| r.base.lib.entries()[nr(0)].id);
    assert!(h.read(|r| !r.base.lib.heat().contains_key(&id)), "nothing recorded for the new file");
    // Nor where it stopped, as the player is left with the old one on.
    h.update(|r, _| {
        r.base.lib.watch_mut().remove(&id);
        r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record);
    });
    assert!(h.read(|r| !r.base.lib.watch().contains_key(&id)), "no place recorded for the new file");
}

/// A frame step at the end of a video that loops has no frame to stop at, and
/// mpv played on from the start, with its sound, also behind the lock.
#[gpui::test]
fn a_frame_step_at_the_end_does_not_play_on(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clip = clips.canonicalize().unwrap().join("a.webm");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&clip)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    h.wait_for(|r| Some(r.viewer.panes[0].play.video.as_ref()?.status().1).filter(|&d| d > 0.0)).unwrap();
    // As mpv is left by such a step.
    h.update(|r, _| {
        r.viewer.panes[0].state_mut().play.paused = true;
        r.viewer.panes[0].play.video.as_ref().unwrap().set_paused(false);
    });
    let paused = |r: &Rosier| r.viewer.panes[0].play.video.as_ref().unwrap().is_paused();
    h.update(|r, cx| r.tick(cx));
    assert!(!h.read(paused), "a step gets time to show its frame");
    for _ in 0..6 {
        h.update(|r, cx| r.tick(cx));
    }
    assert!(h.read(paused));
    // And with the library open over it.
    h.keys("escape");
    h.update(|r, _| r.viewer.panes[0].play.video.as_ref().unwrap().set_paused(false));
    for _ in 0..7 {
        h.update(|r, cx| r.tick(cx));
    }
    assert!(h.read(|r| r.base.nav.in_library() && paused(r)));
}

/// A minute-long video named `name` in the library, playing in pane 0. None
/// without libmpv.
pub(super) fn a_long_video(cx: &mut TestAppContext, name: &str) -> Option<(Harness, PathBuf)> {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return None;
    }
    let mut h = Harness::open(cx, true);
    let film = h.read(|r| r.base.lib.sources()[0].path.join(name));
    std::fs::copy(rosier_media::test_dir::from_root("tests/screens/replaced/long.webm"), &film).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&film).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    Some((h, film))
}

/// Pauses the video of pane `ix` and takes it to `to` seconds.
pub(super) fn stand_at(h: &mut Harness, ix: usize, to: f64) {
    h.update(|r, _| {
        let p = &mut r.viewer.panes[ix];
        p.state_mut().play.paused = true;
        let v = p.play.video.as_ref().unwrap();
        v.set_paused(true);
        v.seek_to(to);
    });
    let there = h.wait_for(|r| ((r.viewer.panes[ix].play.video.as_ref()?.status().0 - to).abs() < 1.5).then_some(()));
    assert!(there.is_some(), "it never gets to {to} s");
}

pub(super) fn kept_place(h: &mut Harness, film: &Path) -> Option<f64> {
    h.read(|r| r.base.lib.watch().get(&r.base.lib.entries()[r.base.lib.find(film)?].id).map(|w| w.position))
}

/// A video opened before private mode and sought in it keeps the place it had,
/// until it plays on in public.
#[gpui::test]
fn a_video_sought_in_private_mode_keeps_its_place(cx: &mut TestAppContext) {
    let Some((mut h, film)) = a_long_video(cx, "film.webm") else { return };
    stand_at(&mut h, 0, 10.0);
    h.update(|r, cx| r.tick(cx));
    let before = kept_place(&mut h, &film).unwrap();
    assert!((before - 10.0).abs() < 2.0);
    h.keys("ctrl-shift-n");
    stand_at(&mut h, 0, 40.0);
    h.update(|r, cx| r.tick(cx));
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.tick(cx);
        r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record);
    });
    assert_eq!(kept_place(&mut h, &film), Some(before));
    // On from there it counts again.
    stand_at(&mut h, 0, 45.0);
    h.update(|r, cx| r.tick(cx));
    assert!((kept_place(&mut h, &film).unwrap() - 45.0).abs() < 2.0);
}

/// A video written over while it plays starts from its beginning when its pane
/// comes back to a larger split. It began where the old one was.
#[gpui::test]
fn a_video_written_over_does_not_come_back_at_the_old_place(cx: &mut TestAppContext) {
    let Some((mut h, film)) = a_long_video(cx, "film.webm") else { return };
    h.keys("2");
    let i = h.read(|r| r.base.lib.find(&film)).unwrap();
    h.update(|r, cx| r.play_in_pane(1, i, cx));
    assert!(h.wait_frame(1));
    stand_at(&mut h, 1, 30.0);
    let was = h.read(|r| r.base.lib.entries()[i].size);
    let mut longer = std::fs::read(&film).unwrap();
    *longer.last_mut().unwrap() ^= 1;
    longer.extend([0; 64]);
    std::fs::write(&film, longer).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries()[r.base.lib.find(&film)?].size != was)
            .then_some(()))
            .is_some()
    );
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        r.set_split(2, cx);
    });
    assert!(
        h.wait_for(|r| (r.viewer.panes[1].on_screen() && r.viewer.panes[1].play.video.is_some()).then_some(()))
            .is_some()
    );
    let at = h.wait_for(|r| r.viewer.panes[1].play.video.as_ref().map(|v| v.status()).filter(|s| s.1 > 0.0)).unwrap().0;
    assert!(at < 10.0, "it starts at {at} s");
}

/// A video renamed in case only while it plays goes on having its place kept.
#[gpui::test]
fn a_video_renamed_in_case_has_its_place_kept(cx: &mut TestAppContext) {
    let Some((mut h, film)) = a_long_video(cx, "film.webm") else { return };
    let renamed = film.with_file_name("Film.webm");
    h.update(|r, cx| {
        let mut entries = r.base.lib.entries().to_vec();
        entries.iter_mut().filter(|e| e.path == film).for_each(|e| e.path.clone_from(&renamed));
        entries.sort_by(|a, b| rosier_media::media::natural_cmp(&a.path, &b.path));
        relist(r, entries, cx);
    });
    assert_eq!(
        h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf)),
        Some(renamed.clone())
    );
    stand_at(&mut h, 0, 20.0);
    h.update(|r, cx| r.tick(cx));
    assert!(kept_place(&mut h, &renamed).is_some_and(|at| (at - 20.0).abs() < 2.0));
}

/// Page Up a few seconds into a chapter goes back to its start, and says so.
#[gpui::test]
fn page_up_names_the_chapter_it_goes_to(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let film = h.read(|r| r.base.lib.sources()[0].path.join("tracks.mkv"));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv"), &film).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&film).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| (r.viewer.panes[0].play.video.as_ref()?.chapters().len() > 1).then_some(())).is_some());
    let marks = h.read(|r| r.viewer.panes[0].play.video.as_ref().unwrap().chapters());
    stand_at(&mut h, 0, marks[1] + 8.0);
    h.keys("pageup");
    let said = h.read(|r| r.viewer.note_over(0)).unwrap();
    assert!(said.contains('2'), "{said}");
    let there =
        h.wait_for(|r| ((r.viewer.panes[0].play.video.as_ref()?.status().0 - marks[1]).abs() < 1.0).then_some(()));
    assert!(there.is_some());
}

/// The same with the video in two panes, sought in the second.
#[gpui::test]
fn a_video_in_two_panes_sought_in_private_mode_keeps_its_place(cx: &mut TestAppContext) {
    let Some((mut h, film)) = a_long_video(cx, "film.webm") else { return };
    h.keys("2");
    let i = h.read(|r| r.base.lib.find(&film)).unwrap();
    h.update(|r, cx| r.play_in_pane(1, i, cx));
    assert!(h.wait_frame(1));
    (0..2).for_each(|ix| stand_at(&mut h, ix, 10.0));
    h.update(|r, cx| r.tick(cx));
    let before = kept_place(&mut h, &film);
    h.keys("ctrl-shift-n");
    stand_at(&mut h, 1, 40.0);
    h.keys("ctrl-shift-n");
    h.update(|r, cx| (0..3).for_each(|_| r.tick(cx)));
    assert!(kept_place(&mut h, &film).is_some_and(|at| (at - before.unwrap()).abs() < 1.0));
}
