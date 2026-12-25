//! The lock: what it hides and stops, what takes it away, and the dialogs for
//! its password.

use super::*;
use crate::lock::Password;
use crate::ui::drawn_bounds;
use crate::ui_settings::Page;

fn click(h: &mut Harness, name: &str) {
    let at = drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).center();
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
}

fn drawn(name: &str) -> bool {
    drawn_bounds(name).is_some()
}

fn locked(h: &mut Harness) -> bool {
    h.read(|r| r.locked.is_some())
}

fn waits_for(h: &mut Harness, what: &str, ready: impl Fn(&Rosier) -> bool) {
    assert!(h.wait_for(|r| ready(r).then_some(())).is_some(), "{what}");
    h.settle();
}

fn with_password(h: &mut Harness, password: &str) {
    let password = Password::new(password).unwrap();
    h.update(|r, _| r.set_password(Some(password)).unwrap());
}

/// Types `text` a key at a time.
fn type_in(h: &mut Harness, text: &str) {
    for c in text.chars() {
        h.keys(&c.to_string());
    }
}

fn open_privacy(h: &mut Harness) {
    h.keys("ctrl-,");
    click(h, &format!("settings-{:?}", Page::Privacy));
}

#[gpui::test]
fn q_hides_everything_and_q_brings_it_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let selected = h.read(|r| r.selected);
    h.keys("q");
    assert!(locked(&mut h) && drawn("lock-screen"));
    for hidden in ["side-settings", "search", "tb-help", "lock-hint", "lock-ask"] {
        assert!(!drawn(hidden), "{hidden}");
    }
    // No key of the library or its shortcuts does anything, and says what does.
    h.keys("enter");
    assert!(locked(&mut h) && drawn("lock-hint"));
    h.keys("escape right 4 p ctrl-, ? ctrl-f f ctrl-b ctrl-q");
    let state = h.read(|r| (r.screen, r.settings_window.is_some(), r.show_help, r.pip.is_some(), r.split()));
    assert_eq!(state, (Screen::Browse, false, false, false, 1));
    assert_eq!(h.read(|r| r.selected), selected);
    h.update(|r, cx| r.open_settings(cx));
    assert!(h.read(|r| r.settings_window.is_none()), "nor the menu of macOS");
    h.keys("q");
    assert!(!locked(&mut h) && drawn("side-settings"));
    // From over a dialog, and from the button in the settings.
    h.keys("?");
    h.keys("q");
    assert!(locked(&mut h));
    h.keys("q");
    assert!(h.read(|r| !r.show_help));
    open_privacy(&mut h);
    click(&mut h, "lock-now");
    assert!(locked(&mut h) && h.read(|r| r.settings_window.is_none()));
    h.keys("q");
    // Not while a word is typed.
    h.keys("ctrl-f");
    h.keys("q");
    assert!(!locked(&mut h));
}

/// A video stops, stays stopped once unlocked, and the window no longer
/// carries its name.
#[gpui::test]
fn a_video_stops_and_stays_stopped(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clip = h.read(|r| r.lib.sources[0].path.join("trip/a_clip.mp4"));
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4"), &clip).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let video = h.wait_for(|r| r.lib.find(&clip).filter(|_| !r.indexing)).unwrap();
    // Over and over: it is a second long, and once over the next file shows.
    h.update(|r, _| r.panes[0].repeat_one = true);
    h.update(|r, cx| r.open(video, cx));
    h.settle();
    let still = |r: &Rosier| r.panes[0].video.as_ref().is_some_and(|v| v.is_paused());
    waits_for(&mut h, "it plays", |r| r.panes[0].frame.is_some() && !still(r) && !r.panes[0].paused);
    h.keys("q");
    assert!(h.read(|r| r.panes[0].paused && still(r)), "the player too");
    assert_eq!(h.read(|r| r.window_name.clone()), crate::i18n::t("app.title"));
    h.keys("space");
    assert!(h.read(|r| r.panes[0].paused));
    // Neither does one opened meanwhile.
    h.update(|r, cx| r.open(video, cx));
    assert!(h.read(|r| r.panes[0].paused));
    h.keys("q");
    assert!(h.read(|r| r.panes[0].paused && still(r) && r.screen == Screen::Split));
    assert_ne!(h.read(|r| r.window_name.clone()), crate::i18n::t("app.title"));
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
    type_in(&mut h, "fox-2");
    h.keys("enter");
    waits_for(&mut h, "wrong", |r| r.locked.as_ref().unwrap().ask.as_ref().unwrap().wrong);
    assert_eq!(h.read(|r| crate::lock::read(&r.db_path).unwrap().wait(0)), 0);
    // Emptied, so the right one can follow at once.
    type_in(&mut h, "fox-1");
    h.keys("enter");
    waits_for(&mut h, "unlocked", |r| r.locked.is_none());
    assert!(drawn("side-settings"));
    h.keys("?");
    assert!(h.read(|r| r.show_help), "the keys are the window's again");
    h.keys("escape");

    // A click opens the box too, and Esc puts it away with what was typed.
    h.keys("q");
    click(&mut h, "lock-screen");
    type_in(&mut h, "fo");
    h.keys("escape");
    assert!(!drawn("lock-ask") && locked(&mut h));
    h.keys("space");
    type_in(&mut h, "fox-1");
    click(&mut h, "lock-go");
    waits_for(&mut h, "unlocked", |r| r.locked.is_none());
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
            let ask = r.locked.as_ref().unwrap().ask.as_ref().unwrap();
            ask.wrong
        });
        assert_eq!(h.read(|r| r.lock_wait() > 0), k == 5, "{k}");
    }
    type_in(&mut h, "1234");
    h.keys("enter");
    assert!(locked(&mut h));
    // Starting again does not get around it.
    let mut h = h.restart(cx);
    assert!(locked(&mut h) && h.read(|r| r.lock_wait() > 0));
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
    assert!(h2.read(|r| r.panes.iter().all(|p| p.paused || p.video.is_none())));
    h2.keys("q");
    type_in(&mut h2, "1234");
    h2.keys("enter");
    waits_for(&mut h2, "unlocked", |r| r.locked.is_none());
    h2.update(|r, _| std::fs::remove_file(crate::lock::file(&r.db_path)).unwrap());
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
        h.read(move |r| r.password.as_ref().is_some_and(|q| q.is(&p)) && crate::lock::read(&r.db_path).unwrap().is(&p))
    };
    assert!(!drawn("lock-change"));
    click(&mut h, "lock-password");
    assert!(drawn("password-dialog") && drawn("password-1") && !drawn("password-2"));
    // Too short: Enter goes on, and the button comes back to it.
    type_in(&mut h, "abc");
    h.keys("enter");
    type_in(&mut h, "abc");
    h.keys("enter");
    assert!(drawn("password-dialog") && h.read(|r| r.password.is_none()));
    // The two differ.
    type_in(&mut h, "d");
    h.keys("enter enter");
    assert!(drawn("password-dialog") && h.read(|r| r.password.is_none()));
    type_in(&mut h, "d");
    click(&mut h, "password-ok");
    waits_for(&mut h, "set", |r| r.password.is_some());
    assert!(is(&mut h, "abcd") && !drawn("password-dialog") && drawn("lock-change"));

    // Another, with the one in use first.
    click(&mut h, "lock-change");
    type_in(&mut h, "nope");
    h.keys("tab");
    type_in(&mut h, "Fox!2");
    h.keys("tab");
    type_in(&mut h, "Fox!2");
    h.keys("enter");
    waits_for(&mut h, "asked", |r| r.password.as_ref().is_some_and(|p| p.wait(u64::MAX) == 0 && !p.is("Fox!2")));
    assert!(drawn("password-dialog") && is(&mut h, "abcd"));
    type_in(&mut h, "abcd");
    click(&mut h, "password-ok");
    waits_for(&mut h, "changed", |r| r.password.as_ref().is_some_and(|p| p.is("Fox!2")));
    assert!(is(&mut h, "Fox!2"));

    // Off. Esc leaves it on.
    click(&mut h, "lock-password");
    assert!(drawn("password-0") && !drawn("password-1"));
    h.keys("escape");
    assert!(!drawn("password-dialog") && drawn("settings-window") && h.read(|r| r.password.is_some()));
    click(&mut h, "lock-password");
    type_in(&mut h, "Fox!2");
    h.keys("enter");
    waits_for(&mut h, "off", |r| r.password.is_none());
    assert!(h.read(|r| !crate::lock::file(&r.db_path).exists()));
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
    click(&mut h, "lock-password");
    click(&mut h, "password-0-eye");
    click(&mut h, "password-0");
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
        r.settings_window.as_ref().unwrap().lock.dialog.as_ref().unwrap().fields[0].read(cx).text().len()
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
    click(&mut h, "settings-About");
    click(&mut h, "about-licenses");
    waits_for(&mut h, "read", |r| {
        r.settings_window.as_ref().unwrap().licenses.as_ref().is_some_and(|l| l.all.is_some())
    });
    h.keys("ctrl-f w e b");
    click(&mut h, "settings-close");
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
        r.panes[0].source = Some(crate::pane::PaneSource::Favorites);
        r.toggle_pip(cx);
    });
    waits_for(&mut h, "open", |r| r.pip.is_some());
    assert!(h.update(|r, cx| r.pip_key("q", cx)));
    h.settle();
    assert!(locked(&mut h) && h.read(|r| r.pip.is_none()));
}

/// A dialog closed while the password is looked at does nothing, also not to
/// one opened since.
#[gpui::test]
fn a_dialog_closed_early_changes_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    with_password(&mut h, "1234");
    open_privacy(&mut h);
    click(&mut h, "lock-password");
    type_in(&mut h, "1234");
    h.update(|r, cx| {
        r.change_password(cx);
        r.close_password_dialog(cx);
        r.open_password_dialog(crate::ui_settings::Change::Another, cx);
    });
    h.settle();
    h.settle();
    assert!(h.read(|r| r.password.is_some()), "it is still on");
    assert!(drawn("password-2"), "and the other dialog is open");
}

/// The picture is on the lock screen until the plain card is picked.
#[gpui::test]
fn a_picture_goes_over_the_lock_screen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let from = h.read(|r| r.lib.sources[0].path.join("trip/img_1.jpg"));
    open_privacy(&mut h);
    h.update(|r, cx| r.lock_picture_picked(from, cx));
    let preview = |r: &Rosier| r.settings_window.as_ref().unwrap().lock.preview.is_some();
    waits_for(&mut h, "kept", preview);
    h.update(|r, cx| r.lock_picture_picked("/no/such.png".into(), cx));
    waits_for(&mut h, "not taken", |r| r.settings_window.as_ref().unwrap().lock.bad_picture);
    assert!(h.read(preview), "the one before stays");
    h.keys("q");
    assert!(h.read(|r| r.locked.as_ref().unwrap().has_picture()));
    h.keys("q");
    open_privacy(&mut h);
    click(&mut h, "settings-lock-screen-0");
    assert!(!h.read(preview));
    // The plain one picked while another picture is still read.
    let from = h.read(|r| r.lib.sources[0].path.join("trip/img_2.jpg"));
    h.update(|r, cx| r.lock_picture_picked(from, cx));
    click(&mut h, "settings-lock-screen-0");
    h.settle();
    assert!(h.read(|r| !crate::lock::picture_file(&r.db_path).exists()));
    h.keys("q");
    assert!(!h.read(|r| r.locked.as_ref().unwrap().has_picture()));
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
            for name in ["lock-now", "lock-change", "lock-password"] {
                let b = drawn_bounds(name).unwrap();
                assert!(b.left() >= window.left() && b.right() <= window.right(), "{code} {size:?} {name} {b:?}");
            }
            click(&mut h, "lock-change");
            let dialog = drawn_bounds("password-dialog").unwrap();
            assert!(dialog.top() >= window.top() && dialog.bottom() <= window.bottom(), "{code} {size:?} {dialog:?}");
            assert!(dialog.left() >= window.left() && dialog.right() <= window.right(), "{code} {size:?} {dialog:?}");
            click(&mut h, "password-1");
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
