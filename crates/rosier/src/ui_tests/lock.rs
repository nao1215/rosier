//! The lock: what it hides and stops, what takes it away, and the dialogs for
//! its password.

use super::*;
use crate::lock::Password;
use crate::shell::settings::Page;
use crate::ui::drawn_bounds;

fn drawn(name: &str) -> bool {
    drawn_bounds(name).is_some()
}

fn locked(h: &mut Harness) -> bool {
    h.read(|r| r.shell.lock.covers())
}

fn waits_for(h: &mut Harness, what: &str, ready: impl Fn(&Rosier) -> bool) {
    assert!(h.wait_for(|r| ready(r).then_some(())).is_some(), "{what}");
    h.settle();
}

fn with_password(h: &mut Harness, password: &str) {
    let password = Password::new(password).unwrap();
    h.update(|r, _| r.shell.lock.set_password(&r.base.home, Some(password)).unwrap());
}

/// Types `text` a key at a time.
fn type_in(h: &mut Harness, text: &str) {
    for c in text.chars() {
        h.keys(&c.to_string());
    }
}

pub(super) fn open_privacy(h: &mut Harness) {
    h.keys("ctrl-,");
    h.click(&format!("settings-{:?}", Page::Privacy));
}

#[gpui::test]
fn q_hides_everything_and_q_brings_it_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let selected = h.read(|r| r.browser.tiles.selected());
    h.keys("q");
    assert!(locked(&mut h) && drawn("lock-screen"));
    for hidden in ["side-settings", "search", "tb-help", "lock-hint", "lock-ask"] {
        assert!(!drawn(hidden), "{hidden}");
    }
    // No key of the library or its shortcuts does anything, and says what does.
    h.keys("enter");
    assert!(locked(&mut h) && drawn("lock-hint"));
    h.keys("escape right 4 p ctrl-, ? ctrl-f f ctrl-b ctrl-q");
    let state = h.read(|r| {
        (
            r.base.nav.screen(),
            r.shell.settings_open(),
            r.shell.help_open(),
            r.viewer.pip.window().is_some(),
            r.viewer.panes.len(),
        )
    });
    assert_eq!(state, (Screen::Browse, false, false, false, 1));
    assert_eq!(h.read(|r| r.browser.tiles.selected()), selected);
    h.update(|r, cx| r.open_settings(cx));
    assert!(h.read(|r| !r.shell.settings_open()), "nor the menu of macOS");
    h.keys("q");
    assert!(!locked(&mut h) && drawn("side-settings"));
    // From over a dialog, and from the button in the settings.
    h.keys("?");
    h.keys("q");
    assert!(locked(&mut h));
    assert!(!drawn("help"));
    h.keys("q");
    // What was open is open again.
    assert!(h.read(|r| r.shell.help_open()));
    h.keys("escape");
    open_privacy(&mut h);
    h.click("lock-now");
    assert!(locked(&mut h) && !drawn("lock-now"));
    h.keys("q");
    assert!(h.read(|r| r.shell.settings().unwrap().page == Page::Privacy) && drawn("lock-now"));
    h.keys("escape");
    // The key is written as a large letter, and works as one too.
    h.keys("shift-q");
    assert!(locked(&mut h));
    h.keys("shift-q");
    assert!(!locked(&mut h));
    // Not while a word is typed.
    h.keys("ctrl-f");
    h.keys("q");
    assert!(!locked(&mut h));
}

/// A video stops, stays stopped once unlocked, and the window no longer
/// carries its name.
#[gpui::test]
fn a_video_stops_and_stays_stopped(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clip = h.read(|r| r.base.lib.sources()[0].path.join("trip/a_clip.mp4"));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let video = h.wait_for(|r| r.base.lib.find(&clip).filter(|_| !r.base.ingest.is_reading())).unwrap();
    // Over and over: it is a second long, and once over the next file shows.
    h.update(|r, _| r.viewer.panes[0].state_mut().list.order = PlayOrder::RepeatOne);
    h.update(|r, cx| r.open(video, cx));
    h.settle();
    let still = |r: &Rosier| r.viewer.panes[0].play.video.as_ref().is_some_and(|v| v.is_paused());
    waits_for(&mut h, "it plays", |r| {
        r.viewer.panes[0].screen.frame.is_some() && !still(r) && !r.viewer.panes[0].play.paused
    });
    h.keys("q");
    assert!(h.read(|r| r.viewer.panes[0].play.paused && still(r)), "the player too");
    assert_eq!(h.read(|r| r.base.window.name().clone()), crate::i18n::t("app.title"));
    h.keys("space");
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
    // Neither does one opened meanwhile.
    h.update(|r, cx| r.open(video, cx));
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
    h.keys("q");
    assert!(h.read(|r| r.viewer.panes[0].play.paused && still(r) && r.base.nav.in_player()));
    assert_ne!(h.read(|r| r.base.window.name().clone()), crate::i18n::t("app.title"));
}

#[gpui::test]
fn only_the_password_takes_the_lock_away(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    with_password(&mut h, "fox-1");
    h.keys("q");
    assert!(!drawn("lock-ask"), "it looks the same with one");
    h.keys("q");
    assert!(locked(&mut h) && drawn("lock-ask") && !drawn("lock-hint"));
    // The box is in the middle: its text starts 11 px from its edge and its
    // arrow ends 5 px from the other.
    let [panel, text, arrow] = ["lock-ask", "lock-input", "lock-go"].map(|n| drawn_bounds(n).unwrap());
    let room = (text.left() - px(11.0) - panel.left(), panel.right() - px(5.0) - arrow.right());
    assert_eq!(room.0, room.1);
    // It shakes at nothing given, and at the wrong one.
    let shaken = |r: &Rosier, cx: &gpui::App| r.shell.lock.screen()?.ask.as_ref().map(|a| a.input.read(cx).refused);
    assert_eq!(h.update(|r, cx| shaken(r, cx)), Some(0));
    h.keys("enter");
    assert_eq!(h.update(|r, cx| shaken(r, cx)), Some(1));
    type_in(&mut h, "fox-2");
    h.keys("enter");
    waits_for(&mut h, "wrong", |r| r.shell.lock.screen().unwrap().ask.as_ref().unwrap().wrong);
    assert_eq!(h.read(|r| crate::lock::read(&r.base.home).unwrap().wait(0)), 0);
    assert_eq!(h.update(|r, cx| shaken(r, cx)), Some(2));
    // Emptied, so the right one can follow at once.
    type_in(&mut h, "fox-1");
    h.keys("enter");
    waits_for(&mut h, "unlocked", |r| !r.shell.lock.covers());
    assert!(drawn("side-settings"));
    h.keys("?");
    assert!(h.read(|r| r.shell.help_open()), "the keys are the window's again");
    h.keys("escape");

    // A click opens the box too, and Esc puts it away with what was typed.
    h.keys("q");
    h.click("lock-screen");
    type_in(&mut h, "fo");
    h.keys("escape");
    assert!(!drawn("lock-ask") && locked(&mut h));
    h.keys("space");
    type_in(&mut h, "fox-1");
    h.click("lock-go");
    waits_for(&mut h, "unlocked", |r| !r.shell.lock.covers());
}

#[gpui::test]
fn after_five_wrong_ones_the_right_one_waits_too(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    with_password(&mut h, "1234");
    h.keys("q");
    h.keys("space");
    for k in 1..=5 {
        type_in(&mut h, "9999");
        h.keys("enter");
        waits_for(&mut h, "looked at", |r| {
            let ask = r.shell.lock.screen().unwrap().ask.as_ref().unwrap();
            ask.wrong
        });
        assert_eq!(h.read(|r| r.shell.lock.wait() > 0), k == 5, "{k}");
    }
    type_in(&mut h, "1234");
    h.keys("enter");
    assert!(locked(&mut h));
    // Starting again does not get around it.
    let mut h = h.restart(cx);
    assert!(locked(&mut h) && h.read(|r| r.shell.lock.wait() > 0));
}

/// With a password a start is locked before anything shows, also one with a
/// file. Without the file of the password it is not.
#[gpui::test]
fn a_start_with_a_password_is_locked(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let mut h2 = {
        h.keys("right enter");
        h.update(|r, _| r.save_session());
        with_password(&mut h, "1234");
        h.restart(cx)
    };
    assert!(locked(&mut h2) && drawn("lock-screen") && !drawn("side-settings"));
    assert!(h2.read(|r| r.viewer.panes.iter().all(|p| p.play.paused || p.play.video.is_none())));
    h2.keys("q");
    type_in(&mut h2, "1234");
    h2.keys("enter");
    waits_for(&mut h2, "unlocked", |r| !r.shell.lock.covers());
    h2.update(|r, _| std::fs::remove_file(r.base.home.lock()).unwrap());
    let mut h3 = h2.restart(cx);
    assert!(!locked(&mut h3));
}

/// The dialogs set a password, change it and turn it off, and take only what
/// can be one.
#[gpui::test]
fn the_password_is_set_changed_and_turned_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_privacy(&mut h);
    let is = |h: &mut Harness, p: &str| {
        let p = p.to_string();
        h.read(move |r| {
            r.shell.lock.password().is_some_and(|q| q.is(&p)) && crate::lock::read(&r.base.home).unwrap().is(&p)
        })
    };
    assert!(!drawn("lock-change"));
    h.click("lock-password");
    assert!(drawn("password-dialog") && drawn("password-1") && !drawn("password-2"));
    // Too short: Enter goes on, and the button comes back to it.
    type_in(&mut h, "abc");
    h.keys("enter");
    type_in(&mut h, "abc");
    h.keys("enter");
    assert!(drawn("password-dialog") && h.read(|r| !r.shell.lock.has_password()));
    // The two differ.
    type_in(&mut h, "d");
    h.keys("enter enter");
    assert!(drawn("password-dialog") && h.read(|r| !r.shell.lock.has_password()));
    type_in(&mut h, "d");
    h.click("password-ok");
    waits_for(&mut h, "set", |r| r.shell.lock.has_password());
    assert!(is(&mut h, "abcd") && !drawn("password-dialog") && drawn("lock-change"));

    // Another, with the one in use first.
    h.click("lock-change");
    type_in(&mut h, "nope");
    h.keys("tab");
    type_in(&mut h, "Fox!2");
    h.keys("tab");
    type_in(&mut h, "Fox!2");
    h.keys("enter");
    waits_for(&mut h, "asked", |r| r.shell.lock.password().is_some_and(|p| p.wait(u64::MAX) == 0 && !p.is("Fox!2")));
    assert!(drawn("password-dialog") && is(&mut h, "abcd"));
    type_in(&mut h, "abcd");
    h.click("password-ok");
    waits_for(&mut h, "changed", |r| r.shell.lock.password().is_some_and(|p| p.is("Fox!2")));
    assert!(is(&mut h, "Fox!2"));

    // Off. Esc leaves it on.
    h.click("lock-password");
    assert!(drawn("password-0") && !drawn("password-1"));
    h.keys("escape");
    assert!(!drawn("password-dialog") && drawn("settings-window") && h.read(|r| r.shell.lock.has_password()));
    h.click("lock-password");
    type_in(&mut h, "Fox!2");
    h.keys("enter");
    waits_for(&mut h, "off", |r| !r.shell.lock.has_password());
    assert!(h.read(|r| !r.base.home.lock().exists()));
    h.keys("escape");
    assert!(!drawn("settings-window"));
    h.keys("q");
    assert!(locked(&mut h));
    h.keys("q");
    assert!(!locked(&mut h));
}

/// A long password goes out of the box on the left, with the end in view, and
/// comes back as it is taken away.
#[gpui::test]
fn the_end_of_a_long_password_stays_in_view(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_privacy(&mut h);
    h.click("lock-password");
    h.click("password-0-eye");
    h.click("password-0");
    let (field, eye) = (drawn_bounds("password-0").unwrap(), drawn_bounds("password-0-eye").unwrap());
    let text = || drawn_bounds("password-0-text").unwrap();
    let mut went_out = 0;
    for k in 1..=70 {
        h.keys("w");
        let cursor = drawn_bounds("password-0-cursor").unwrap();
        assert!(cursor.left() > field.left() && cursor.right() <= eye.left(), "{k}: {cursor:?} in {field:?}");
        // At the left edge as long as all of it fits.
        if text().left() < field.left() {
            went_out += 1;
            assert!(eye.left() - cursor.right() < px(8.0), "{k}: the end is at the right edge");
        } else {
            assert_eq!(went_out, 0, "{k}");
        }
    }
    assert!(went_out > 10, "{went_out}");
    let kept = |r: &Rosier, cx: &gpui::App| {
        r.shell.settings().unwrap().lock.dialog.as_ref().unwrap().fields[0].read(cx).text().len()
    };
    assert_eq!(h.update(|r, cx| kept(r, cx)), crate::lock::MAX_LEN, "no more than can be set");
    for _ in 0..60 {
        h.keys("backspace");
    }
    assert_eq!(text().left(), field.left(), "all of it is in view again");
}

/// The box the keys were in goes with the settings, and the library has them
/// again.
#[gpui::test]
fn the_keys_come_back_from_a_box_in_the_settings(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-,");
    h.click("settings-About");
    h.click("about-licenses");
    waits_for(&mut h, "read", |r| r.shell.settings().unwrap().licenses.as_ref().is_some_and(|l| l.all.is_some()));
    h.keys("ctrl-f w e b");
    h.click("settings-close");
    h.keys("q");
    assert!(locked(&mut h));
}

/// A video sent to picture in picture hides too when the library behind it has
/// no folder yet.
#[gpui::test]
fn picture_in_picture_over_the_first_screen_locks(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| r.lock(cx));
    assert!(!locked(&mut h), "there is nothing to hide");
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().list.source = Some(crate::pane::PaneSource::Favorites);
        r.toggle_pip(cx);
    });
    waits_for(&mut h, "open", |r| r.viewer.pip.window().is_some());
    h.update(|r, cx| {
        r.viewer.controls.set_interval(Some((0, 1, std::time::Instant::now())));
        r.lock(cx);
        assert_eq!(r.viewer.controls.interval(), None, "nothing goes on while a button is held");
    });
    h.settle();
    assert!(locked(&mut h) && h.read(|r| r.viewer.pip.window().is_none()));
    h.keys("q");
    waits_for(&mut h, "it is back", |r| r.viewer.pip.window().is_some() && !r.shell.lock.covers());
}

/// A dialog closed while the password is looked at does nothing, also not to
/// one opened since.
#[gpui::test]
fn a_dialog_closed_early_changes_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    with_password(&mut h, "1234");
    open_privacy(&mut h);
    h.click("lock-password");
    type_in(&mut h, "1234");
    h.update(|r, cx| {
        let (settings, base) = (r.shell.settings_mut().unwrap(), &mut r.base);
        settings.lock.dialog.as_mut().unwrap().go(&base.home, cx);
        settings.lock.close_dialog(&mut base.window, cx);
        settings.lock.open_dialog(crate::shell::settings::Change::Another, cx);
    });
    h.settle();
    h.settle();
    assert!(h.read(|r| r.shell.lock.has_password()), "it is still on");
    assert!(drawn("password-2"), "and the other dialog is open");
}

/// One of rosier's pictures covers the window from the start, or the user's own.
/// That one stays to pick again until it is taken away or its file is deleted.
#[gpui::test]
fn a_picture_goes_over_the_lock_screen(cx: &mut TestAppContext) {
    const OURS: Option<(i32, i32)> = Some((2560, 1600));
    let mut h = Harness::open(cx, true);
    let from = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    let mine = from.clone();
    let shown = |h: &mut Harness| {
        h.keys("q");
        let size = h.read(|r| r.shell.lock.screen().unwrap().picture_size());
        h.keys("q");
        size
    };
    let ready = |r: &Rosier| !r.shell.settings().unwrap().lock.loading;
    assert_eq!(shown(&mut h), OURS);
    open_privacy(&mut h);
    waits_for(&mut h, "read", ready);
    assert_eq!(h.read(|r| r.shell.settings().unwrap().lock.previews.len()), 5);
    assert!(!drawn("lock-screen-own"));
    h.update(|r, cx| r.shell.lock.take_picture(from, cx));
    let previews = |r: &Rosier| r.shell.settings().unwrap().lock.previews.len();
    waits_for(&mut h, "kept", |r| previews(r) == 6);
    assert!(drawn("lock-screen-own"));
    h.update(|r, cx| r.shell.lock.take_picture("/no/such.png".into(), cx));
    waits_for(&mut h, "not taken", |r| r.shell.settings().unwrap().lock.bad_picture);
    waits_for(&mut h, "the one before stays", |r| previews(r) == 6);
    assert_eq!(shown(&mut h), Some((72, 48)));
    open_privacy(&mut h);
    waits_for(&mut h, "read", ready);
    h.click("lock-screen-mist");
    assert_eq!(h.read(previews), 6);
    assert_eq!(shown(&mut h), OURS);
    h.click("lock-screen-own");
    assert_eq!(shown(&mut h), Some((72, 48)));
    h.click("lock-screen-remove");
    assert_eq!(h.read(previews), 5);
    assert_eq!(h.read(|r| r.base.settings.background), crate::prefs::Background::Mist, "not the press's");
    assert_eq!(shown(&mut h), OURS);
    // Deleted on the disk, it goes the next time the window is locked.
    let gone = mine.with_file_name("gone.jpg");
    std::fs::copy(&mine, &gone).unwrap();
    h.update(|r, cx| r.shell.lock.take_picture(gone.clone(), cx));
    waits_for(&mut h, "kept", |r| previews(r) == 6);
    std::fs::remove_file(&gone).unwrap();
    h.keys("q");
    waits_for(&mut h, "gone", |r| !r.base.home.lock_picture().exists());
    assert_eq!(h.read(|r| r.shell.lock.screen().unwrap().picture_size()), OURS);
    h.keys("q");
    assert_eq!(h.read(previews), 5);
    // One of rosier's picked while another picture is still read.
    let from = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    h.update(|r, cx| r.shell.lock.take_picture(from, cx));
    h.click("lock-screen-dunes");
    h.settle();
    assert!(h.read(|r| !r.base.settings.own_background));
    assert_eq!(shown(&mut h), OURS);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.base.settings.background), crate::prefs::Background::Dunes);
}

/// How much neighboring pixels differ, in the line of `image` where they do most.
pub(super) fn lines(image: &gpui::RenderImage) -> Option<u64> {
    let (w, px) = (i32::from(image.size(0).width) as usize, image.as_bytes(0).unwrap());
    px.chunks(w * 4).map(|l| l.windows(5).step_by(4).map(|p| u64::from(p[0].abs_diff(p[4]))).sum::<u64>()).max()
}

/// With the thumbnails blurred no tile shows its picture, under the pointer and
/// selected too, also while it moves. The open file is as it is.
#[gpui::test]
fn blurred_thumbnails_stay_blurred_until_a_file_is_open(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let name = |r: &Rosier, n: &str| r.base.lib.entries().named(n).unwrap();
    // How much neighboring pixels differ across the thumbnail of `n`.
    let detail = |h: &mut Harness, n: &'static str| {
        let i = h.read(|r| name(r, n));
        lines(&h.wait_for(|r| r.base.pictures.grid().get(i).cloned()).unwrap())
    };
    // Black and white columns, which a blur makes gray.
    let bars = h.read(|r| r.base.lib.sources()[0].path.join("trip/bars.png"));
    image::RgbImage::from_fn(256, 256, |x, _| image::Rgb([if x / 8 % 2 == 0 { 0 } else { 255 }; 3]))
        .save(&bars)
        .unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&bars).filter(|_| !r.base.ingest.is_reading())).is_some());
    let sharp = detail(&mut h, "bars.png").unwrap();
    assert!(sharp > 2000, "{sharp}");
    open_privacy(&mut h);
    h.click("settings-blur-0");
    h.keys("escape");
    let i = h.read(|r| name(r, "bars.png"));
    h.update(|r, cx| {
        r.browser.select(i);
        r.base.settings.video_tiles = crate::prefs::TileMotion::All;
        r.base.settings.book_tiles = crate::prefs::TileMotion::All;
        cx.notify();
    });
    let blurred = detail(&mut h, "bars.png").unwrap();
    assert!(blurred * 8 < sharp, "{blurred} against {sharp}");
    // Lighter, by the slider.
    open_privacy(&mut h);
    let bar = drawn_bounds("settings-blur-strength").unwrap();
    h.cx.simulate_click(gpui::point(bar.left() + px(0.5), bar.center().y), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.base.settings.blur_strength), 0);
    // It follows the pointer all the way.
    let steps: HashSet<u8> = (0..30)
        .map(|k| {
            let at = gpui::point(bar.left() + px(20.0 + 2.0 * k as f32), bar.center().y);
            h.cx.simulate_click(at, Modifiers::none());
            h.read(|r| r.base.settings.blur_strength)
        })
        .collect();
    assert_eq!(steps.len(), 30, "{steps:?}");
    h.cx.simulate_click(gpui::point(bar.left() + px(0.5), bar.center().y), Modifiers::none());
    h.settle();
    h.keys("escape");
    let lighter = h
        .wait_for(|r| (!r.base.pictures.grid().needs(i)).then_some(()))
        .and_then(|()| detail(&mut h, "bars.png"))
        .unwrap();
    assert!(lighter > blurred * 2 && lighter * 2 < sharp, "{lighter} between {blurred} and {sharp}");
    h.keys("enter");
    assert!(h.wait_frame(0));
    let open = h.read(|r| r.viewer.panes[0].screen.frame.clone()).unwrap();
    // A small picture is enlarged a whole number of times (`resize::roomy`).
    assert_eq!(open.size(0).width.0 % 256, 0);
    let px = open.as_bytes(0).unwrap();
    assert!(px.chunks(4).any(|p| p[0] == 0) && px.chunks(4).any(|p| p[0] == 255), "as sharp as it is");
    // So is the filmstrip under it. The library's own stay blurred, and are
    // there at once on the way back.
    h.update(|r, cx| {
        r.viewer.controls.set_shown(true);
        cx.notify();
    });
    let strip = h.wait_for(|r| r.base.pictures.strip().get(i).cloned()).expect("in the filmstrip");
    assert!(lines(&strip).unwrap() * 10 > sharp * 9);
    h.keys("escape");
    assert!(h.read(|r| r.base.nav.in_library() && !r.base.pictures.strip().in_use()));
    assert!(lines(&h.read(|r| r.base.pictures.grid().get(i).cloned()).unwrap()).unwrap() * 2 < sharp);
    h.keys("enter");
    // It lasts, and off they are sharp again.
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.read(|r| r.base.settings.blur_thumbs));
    h.update(|r, cx| {
        r.base.settings.blur_thumbs = false;
        r.base.nav.set(Screen::Browse);
        cx.notify();
    });
    h.settle();
    // From the disk cache this time, which had it sharp all along.
    let again = detail(&mut h, "bars.png").unwrap();
    assert!(again * 10 > sharp * 9, "{again} against {sharp}");
}

/// Every text fits its dialog in every language, in a small window too.
#[gpui::test]
fn the_lock_fits_in_every_language(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    with_password(&mut h, "1234");
    for size in [(1280.0, 800.0), (480.0, 700.0)] {
        h.cx.simulate_resize(gpui::size(px(size.0), px(size.1)));
        for (lang, (code, ..)) in crate::i18n::LANGS.iter().enumerate() {
            crate::i18n::set(lang);
            open_privacy(&mut h);
            let window = drawn_bounds("settings-window").unwrap();
            for name in ["lock-now", "lock-after", "lock-change", "lock-password"] {
                let b = drawn_bounds(name).unwrap();
                assert!(b.left() >= window.left() && b.right() <= window.right(), "{code} {size:?} {name} {b:?}");
            }
            h.click("lock-change");
            let dialog = drawn_bounds("password-dialog").unwrap();
            assert!(dialog.top() >= window.top() && dialog.bottom() <= window.bottom(), "{code} {size:?} {dialog:?}");
            assert!(dialog.left() >= window.left() && dialog.right() <= window.right(), "{code} {size:?} {dialog:?}");
            h.click("password-1");
            h.keys("a");
            let dialog = drawn_bounds("password-dialog").unwrap();
            assert!(dialog.bottom() <= window.bottom(), "{code} {size:?} {dialog:?}");
            for name in ["password-rule", "password-2", "password-cancel", "password-ok"] {
                let b = drawn_bounds(name).unwrap();
                assert!(b.left() >= dialog.left() && b.right() <= dialog.right(), "{code} {size:?} {name} {b:?}");
                assert!(b.bottom() <= dialog.bottom(), "{code} {size:?} {name} {b:?}");
            }
            h.keys("escape escape");
        }
    }
    crate::i18n::set(0);
}

/// A password set in another window of rosier shows as set in the settings,
/// which then ask for it before another takes its place.
#[gpui::test]
fn a_password_set_in_another_window_is_known(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    with_password(&mut h, "fox4321");
    // As this window was before the other set it.
    h.update(|r, _| r.shell.lock.keep_password(None));
    open_privacy(&mut h);
    assert!(h.read(|r| r.shell.lock.has_password()));
}

/// As if nobody had used rosier for `minutes`.
fn left_for(h: &mut Harness, minutes: u64) {
    h.update(|r, cx| {
        r.base.input.used_last_at(std::time::SystemTime::now() - Duration::from_secs(60 * minutes));
        r.tick(cx);
    });
    h.settle();
}

#[gpui::test]
fn it_locks_after_the_minutes_set(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    left_for(&mut h, 600);
    assert!(!locked(&mut h), "off as rosier comes");
    open_privacy(&mut h);
    h.click("lock-after");
    h.click("lock-after-5");
    assert_eq!(h.read(|r| (r.base.settings.lock_after, r.shell.settings().unwrap().list)), (5, None));
    h.keys("escape");
    left_for(&mut h, 4);
    assert!(!locked(&mut h));
    left_for(&mut h, 5);
    assert!(locked(&mut h) && drawn("lock-screen"));
    h.keys("q");
    h.update(|r, cx| r.tick(cx));
    assert!(!locked(&mut h), "it counts anew once unlocked");
    // A clock that was put back.
    h.update(|r, cx| {
        r.base.input.used_last_at(std::time::SystemTime::now() + Duration::from_secs(3600));
        r.tick(cx);
    });
    left_for(&mut h, 5);
    assert!(locked(&mut h));
}

/// Keys, also in the search box, and the mouse start the time anew.
#[gpui::test]
fn using_rosier_puts_the_lock_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| r.base.settings.lock_after = 5);
    let middle = point(px(640.0), px(400.0));
    type Use = fn(&mut Harness, gpui::Point<gpui::Pixels>);
    let uses: [(&str, Use); 5] = [
        ("a key", |h, _| h.keys("right")),
        ("the mouse", |h, at| h.cx.simulate_mouse_move(at, None, Modifiers::none())),
        ("a click", |h, at| h.cx.simulate_click(at, Modifiers::none())),
        ("the wheel", |h, position| {
            let delta = gpui::ScrollDelta::Pixels(point(px(0.0), px(-10.0)));
            h.cx.simulate_event(gpui::ScrollEvent { position, delta, ..Default::default() });
        }),
        ("a word in the search box", |h, _| h.keys("ctrl-f a")),
    ];
    for (what, act) in uses {
        h.update(|r, _| r.base.input.used_last_at(std::time::SystemTime::now() - Duration::from_secs(4 * 60)));
        act(&mut h, middle);
        let since = h.read(|r| r.base.input.last_used().elapsed().unwrap());
        assert!(since < Duration::from_secs(60), "{what}: {since:?}");
        assert!(!locked(&mut h), "{what}");
    }
}

/// The first key after the PC slept comes before the clock of rosier ticks. It
/// locks, and does nothing in the library or to the lock.
#[gpui::test]
fn the_first_key_after_a_sleep_only_locks(cx: &mut TestAppContext) {
    for key in ["enter", "q"] {
        let mut h = Harness::open(cx, true);
        h.update(|r, _| {
            r.base.settings.lock_after = 5;
            r.base.input.used_last_at(std::time::SystemTime::now() - Duration::from_secs(3600));
        });
        h.keys(key);
        assert!(locked(&mut h), "{key}");
        assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse, "{key}");
    }
}

#[gpui::test]
fn a_slideshow_puts_the_lock_off_while_it_runs(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| r.base.settings.lock_after = 5);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("space");
    let since = |h: &mut Harness, minutes: u64| {
        h.update(|r, cx| {
            r.base.input.used_last_at(std::time::SystemTime::now() - Duration::from_secs(60 * minutes));
            r.tick(cx);
            r.base.input.last_used().elapsed().unwrap().as_secs()
        })
    };
    assert!(h.read(|r| r.viewer.panes[0].play.slideshow && !r.viewer.panes[0].play.paused));
    assert!(since(&mut h, 4) < 60);
    h.keys("space");
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
    assert!(since(&mut h, 4) >= 240, "paused, it does not");
    // Nor in the library, where it stands still.
    h.keys("space escape");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    assert!(since(&mut h, 4) >= 240);
}

/// A video puts the lock off while it plays, and no longer once it is paused or
/// stays at its end.
#[gpui::test]
fn a_video_puts_the_lock_off_while_it_plays(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clip = h.read(|r| r.base.lib.sources()[0].path.join("trip/a_clip.mp4"));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let video = h.wait_for(|r| r.base.lib.find(&clip).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        r.base.settings.lock_after = 5;
        r.viewer.panes[0].state_mut().list.order = PlayOrder::RepeatOne;
        r.open(video, cx);
    });
    let four = Duration::from_secs(240);
    let ago = |h: &mut Harness| h.update(|r, _| r.base.input.used_last_at(std::time::SystemTime::now() - four));
    ago(&mut h);
    let plays = (0..500).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        h.settle();
        h.update(|r, cx| r.tick(cx));
        h.read(|r| r.base.input.last_used().elapsed().unwrap() < four / 2)
    });
    assert!(plays, "it plays");
    h.update(|r, cx| {
        r.viewer.panes[0].play_pause();
        r.tick(cx);
    });
    h.settle();
    h.update(|r, cx| r.tick(cx));
    ago(&mut h);
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.viewer.panes[0].play.paused && r.base.input.last_used().elapsed().unwrap() >= four));
    // To its end, where it stays.
    h.update(|r, _| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.queue.open(vec![video], 0);
        p.next_mode(true);
        assert!(p.order == PlayOrder::InOrder);
        p.play_pause();
    });
    let mut still = 0;
    let ended = (0..200).any(|_| {
        ago(&mut h);
        std::thread::sleep(Duration::from_millis(30));
        h.update(|r, cx| r.tick(cx));
        h.settle();
        still = if h.read(|r| r.base.input.last_used().elapsed().unwrap() >= four) { still + 1 } else { 0 };
        still > 20
    });
    assert!(ended, "it no longer counts at its end");
    assert!(h.read(|r| r.viewer.panes[0].play.paused && r.viewer.panes[0].current() == Some(video)));
}

/// Picture in picture hears the keys and the mouse too.
#[gpui::test]
fn using_picture_in_picture_puts_the_lock_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| r.base.settings.lock_after = 5);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let pip = h.wait_for(|r| r.viewer.pip.window()).expect("it opens");
    let mut window = gpui::VisualTestContext::from_window(pip.into(), cx);
    for click in [false, true] {
        let rosier = h.view.clone();
        window.update(|_, app| {
            rosier
                .update(app, |r, _| r.base.input.used_last_at(std::time::SystemTime::now() - Duration::from_secs(240)));
        });
        if click {
            window.simulate_mouse_move(point(px(20.0), px(20.0)), None, Modifiers::none());
        } else {
            window.simulate_keystrokes("space");
        }
        let since = window.update(|_, app| rosier.read(app).base.input.last_used().elapsed().unwrap());
        assert!(since < Duration::from_secs(60), "{click}: {since:?}");
    }
}

/// A pane whose slideshow lost its last file plays nothing, so it does not keep
/// the lock off for the picture beside it.
#[gpui::test]
fn an_emptied_slideshow_does_not_put_the_lock_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| r.base.settings.lock_after = 5);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        let mut empty = crate::pane::Pane::empty();
        empty.state_mut().play.slideshow = true;
        empty.state_mut().play.paused = false;
        r.viewer.panes.add(empty);
        r.base.input.used_last_at(std::time::SystemTime::now() - Duration::from_secs(4 * 60));
        r.tick(cx);
    });
    assert!(h.read(|r| r.base.input.last_used().elapsed().unwrap().as_secs()) >= 240);
}
