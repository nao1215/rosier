//! The lock screen. Q puts a picture over everything and stops
//! what plays. Q again takes it away, or the password when there is one.
//!
//! While it is on, nothing else of the window is drawn, so nothing else hears
//! a press, a drop or a key.

use crate::home::Home;

use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, DispatchPhase, Entity, KeyDownEvent, MouseButton, ObjectFit, WeakEntity,
    Window, div, img, prelude::*, px,
};

use crate::app::{Rosier, now_secs};
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::jobs;
use crate::lock::{self, Password};
use crate::prefs::{Chosen, Settings};
use crate::render_images::{Drawable, to_render_image};
use crate::theme;
use crate::ui::{icon, identified};
use crate::ui_secret::{SecretEvent, SecretInput};
use crate::window::MainWindow;

/// How long the line about Q stays.
const HINT: Duration = Duration::from_secs(3);
/// How long the box stays without a key.
const ASK: Duration = Duration::from_secs(10);

/// What locks the window, and the screen over it while it is locked.
#[derive(Default)]
pub(crate) struct Lock {
    /// The lock screen, while it is over everything.
    screen: Option<Locked>,
    /// Counts the pictures picked for the lock screen, so that only the last is kept.
    picks: u32,
    /// What the lock screen asks for, if there is one.
    password: Option<Password>,
}

/// Proof that the lock screen is not up, for what must not happen under it: a
/// video that sounds, a window that opens. Only `Lock::unlocked` makes one, and
/// it is not kept: work that ends later asks the lock again.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Unlocked(());

/// The lock screen while it is there.
pub(crate) struct Locked {
    picture: Option<Drawable>,
    /// The box for the password is open.
    pub(crate) ask: Option<Ask>,
    /// The line about Q shows.
    pub(crate) hint: bool,
    /// Takes the line or the box away after a time. Another in its place, or
    /// the end of the lock, stops it.
    timer: Option<gpui::Task<()>>,
    /// Picture in picture was open, at this place if it is known, and opens
    /// again with the window.
    pip: Option<Option<gpui::Bounds<gpui::Pixels>>>,
    /// The board was open, and opens again with the window.
    board: bool,
}

pub(crate) struct Ask {
    pub(crate) input: Entity<SecretInput>,
    /// What was given last was not the password.
    pub(crate) wrong: bool,
    checking: bool,
    _events: gpui::Subscription,
}

#[cfg(test)]
impl Lock {
    pub(crate) fn screen(&self) -> Option<&Locked> {
        self.screen.as_ref()
    }

    pub(crate) fn password(&self) -> Option<&Password> {
        self.password.as_ref()
    }
}

#[cfg(test)]
impl Locked {
    /// The size of what covers the window.
    pub(crate) fn picture_size(&self) -> Option<(i32, i32)> {
        self.picture.as_ref().map(|p| (p.size(0).width.into(), p.size(0).height.into()))
    }
}

/// Whether `key` is Q alone. Shift and Caps Lock make no difference, as the key
/// is written with the large letter.
pub(crate) fn is_lock_key(key: &gpui::Keystroke) -> bool {
    let mods = &key.modifiers;
    key.key.eq_ignore_ascii_case("q") && !(mods.control || mods.alt || mods.platform || mods.function)
}

/// Notes the mouse over the whole of a window before anything in it hears of it.
pub(crate) fn watch_mouse(rosier: WeakEntity<Rosier>) -> impl IntoElement {
    fn watch<E: gpui::MouseEvent>(rosier: &WeakEntity<Rosier>, window: &mut Window) {
        let rosier = rosier.clone();
        window.on_mouse_event(move |_: &E, phase, _, app| {
            if phase == DispatchPhase::Capture {
                note_use(&rosier, app);
            }
        });
    }
    crate::ui::on_window(move |window| {
        watch::<gpui::MouseMoveEvent>(&rosier, window);
        watch::<gpui::MouseDownEvent>(&rosier, window);
        watch::<gpui::ScrollEvent>(&rosier, window);
        watch::<gpui::PinchEvent>(&rosier, window);
    })
}

/// A key or the mouse was used. One that comes too late, as the first after the
/// PC slept, locks the window and does nothing else.
fn note_use(rosier: &WeakEntity<Rosier>, app: &mut App) {
    if rosier.update(app, |this, cx| this.used(cx)).unwrap_or(false) {
        app.stop_propagation();
    }
}

impl Lock {
    /// Whether the lock screen covers the window, for what draws and what takes keys.
    pub(crate) fn covers(&self) -> bool {
        self.screen.is_some()
    }

    /// The proof that the lock screen is not up, if it is not.
    pub(crate) fn unlocked(&self) -> Option<Unlocked> {
        self.screen.is_none().then_some(Unlocked(()))
    }

    pub(crate) fn has_password(&self) -> bool {
        self.password.is_some()
    }

    pub(crate) fn keep_password(&mut self, password: Option<Password>) {
        self.password = password;
    }

    /// Keeps `password` from now on, or none, also in the lock file of `home`.
    pub(crate) fn set_password(&mut self, home: &Home, password: Option<Password>) -> anyhow::Result<()> {
        lock::write(home, password.as_ref())?;
        self.keep_password(password);
        Ok(())
    }

    /// Reads the password again, which another rosier may have changed.
    pub(super) fn read_password_again(&mut self, home: &Home) {
        self.password = lock::read_again(home, self.password.take());
    }

    /// Seconds until the next password is taken.
    pub(crate) fn wait(&self) -> u64 {
        self.password.as_ref().map_or(0, |p| p.wait(now_secs() as u64))
    }

    /// Notes that the board was open as the window was locked, for it to open again with the
    /// window. Returns false when it is not locked.
    pub(crate) fn board_comes_back(&mut self) -> bool {
        self.screen.as_mut().map(|screen| screen.board = true).is_some()
    }

    /// Whether the board waits for the end of the lock.
    pub(crate) fn board_is_behind(&self) -> bool {
        self.screen.as_ref().is_some_and(|screen| screen.board)
    }

    /// Notes that picture in picture was open as the window was locked, `at` its place if that is
    /// known. Returns false when it is not locked.
    pub(crate) fn pip_comes_back(&mut self, at: Option<gpui::Bounds<gpui::Pixels>>) -> bool {
        self.screen.as_mut().map(|screen| screen.pip = Some(at)).is_some()
    }

    fn asked(&mut self) -> Option<&mut Ask> {
        self.screen.as_mut()?.ask.as_mut()
    }

    fn stop_asking(&mut self, main: &mut MainWindow, cx: &mut Context<Rosier>) {
        if let Some(screen) = &mut self.screen {
            screen.ask = None;
            screen.hint = false;
            main.give_keys_back();
            cx.notify();
        }
    }

    /// The line under a box of the password: why the last was not taken, or
    /// that Caps Lock is on.
    pub(super) fn password_line(&self, wrong: bool, window: &Window) -> Option<AnyElement> {
        let wait = self.wait();
        let (text, color) = if wait > 0 {
            (tf("lock.wait", &[("n", wait.to_string())]).into(), theme::danger())
        } else if wrong {
            (gpui::SharedString::from(t("lock.wrong")), theme::danger())
        } else if window.capslock().on {
            (t("lock.caps").into(), theme::text_dim())
        } else {
            return None;
        };
        Some(div().text_xs().text_color(color).child(text).into_any_element())
    }

    /// Answers a key or a press that does not unlock.
    fn pressed(&mut self, cx: &mut Context<Rosier>) {
        let asks = self.has_password();
        let Some(screen) = &mut self.screen else { return };
        if !asks {
            screen.hint = true;
            return self.leave_after(HINT, cx);
        }
        match &screen.ask {
            Some(ask) => ask.input.update(cx, |input, cx| {
                input.wants_keys = true;
                cx.notify();
            }),
            None => {
                let input = cx.new(|cx| SecretInput::new("lock-input", cx).with_go("lock-go"));
                input.update(cx, |input, _| input.wants_keys = true);
                let events = cx.subscribe(&input, |this, _, ev, cx| match ev {
                    SecretEvent::Enter => this.shell.lock.try_password(&this.base.home, cx),
                    SecretEvent::Leave => this.shell.lock.stop_asking(&mut this.base.window, cx),
                    SecretEvent::Changed => {
                        if let Some(ask) = this.shell.lock.asked() {
                            ask.wrong = false;
                        }
                        this.shell.lock.leave_after(ASK, cx);
                    }
                    SecretEvent::Next(_) => {}
                });
                screen.ask = Some(Ask { input, wrong: false, checking: false, _events: events });
            }
        }
        self.leave_after(ASK, cx);
    }

    /// Takes the line and the box away after `time`, unless this is called
    /// again before.
    fn leave_after(&mut self, time: Duration, cx: &mut Context<Rosier>) {
        let Some(screen) = &mut self.screen else { return };
        screen.timer = Some(jobs::clock(cx, time, |this: &mut Rosier, cx| {
            this.shell.lock.stop_asking(&mut this.base.window, cx);
            None
        }));
        cx.notify();
    }

    fn try_password(&mut self, home: &Home, cx: &mut Context<Rosier>) {
        let Some(ask) = self.asked() else { return };
        let given = ask.input.read(cx).text().to_owned();
        if ask.checking {
            return;
        }
        if given.is_empty() {
            ask.input.update(cx, |input, cx| input.refuse(cx));
            return self.leave_after(ASK, cx);
        }
        ask.checking = true;
        Self::check_password(home, given, cx, |this, right, cx| {
            if right == Some(true) {
                return this.unlock(cx);
            }
            if let Some(ask) = this.shell.lock.asked() {
                ask.checking = false;
                ask.wrong = right == Some(false);
                ask.input.update(cx, |input, cx| {
                    input.clear(cx);
                    input.refuse(cx);
                });
            }
            this.shell.lock.leave_after(ASK, cx);
        });
    }

    /// Looks in the background whether `given` is the password, and notes the
    /// answer. `then` gets None when it has to wait first (see `wait`).
    pub(super) fn check_password(
        home: &Home,
        given: String,
        cx: &mut Context<Rosier>,
        then: impl FnOnce(&mut Rosier, Option<bool>, &mut Context<Rosier>) + 'static,
    ) {
        let (home, now) = (home.clone(), now_secs() as u64);
        jobs::run(cx, async move { lock::answer(&home, &given, now) }, |this: &mut Rosier, (password, right), cx| {
            this.shell.lock.keep_password(password);
            this.shell.lock.count_down(cx);
            then(this, right, cx);
        });
    }

    /// Draws anew each second while the next password has to wait.
    fn count_down(&self, cx: &mut Context<Rosier>) {
        if self.wait() == 0 {
            return;
        }
        const EVERY: Duration = Duration::from_secs(1);
        jobs::repeat(cx, EVERY, |this: &mut Rosier, cx| {
            if let Some(password) = &mut this.shell.lock.password {
                lock::settle(&this.base.home, password, now_secs() as u64);
            }
            cx.notify();
            (this.shell.lock.wait() > 0).then_some(EVERY)
        });
    }
}

fn picture(settings: &Settings, home: &Home) -> Option<Drawable> {
    lock::screen(home, settings.own_background, settings.background).and_then(to_render_image)
}

/// The picture of the lock screen.
impl Lock {
    /// Has a picture still being read for the lock screen come too late. Returns what tells the
    /// next one from it.
    pub(super) fn pick_anew(&mut self) -> u32 {
        self.picks += 1;
        self.picks
    }

    /// What tells the picture picked last from one picked after it.
    pub(super) fn pick(&self) -> u32 {
        self.picks
    }

    /// Puts the lock screen up. At a start with a password it is there before
    /// anything else.
    pub(crate) fn start(&mut self, settings: &Settings, main: &mut MainWindow, home: &Home, cx: &mut Context<Rosier>) {
        // Read here and now, about 0.03 s: the picture comes with the lock and
        // not after a dark moment that tells there is one.
        let picture = picture(settings, home);
        self.screen = Some(Locked { picture, ask: None, hint: false, timer: None, pip: None, board: false });
        main.give_keys_back();
        self.check_picture(home, cx);
        cx.notify();
    }

    /// Takes the user's picture away once the file it was made from is deleted.
    pub(crate) fn check_picture(&self, home: &Home, cx: &mut Context<Rosier>) {
        let (pick, home) = (self.picks, home.clone());
        jobs::run(cx, async move { lock::origin_gone(&home) }, move |this: &mut Rosier, gone, cx| {
            // Unless another was picked meanwhile, here or by another rosier.
            let Some(origin) = gone.filter(|_| this.shell.lock.picks == pick) else { return };
            if lock::forget_picture_from(&this.base.home, &origin) {
                this.shell.lock_picture_gone(&mut this.base.settings, &this.base.home, cx);
            }
        });
    }

    /// Shows the picture chosen now, if the window is locked.
    fn show_picture_anew(&mut self, settings: &Settings, home: &Home) {
        if let Some(screen) = &mut self.screen {
            screen.picture = picture(settings, home);
        }
    }
}

impl super::Shell {
    /// Takes the user's picture away. One of rosier's is there again.
    pub(super) fn remove_lock_picture(&mut self, settings: &mut Chosen, home: &Home, cx: &mut Context<Rosier>) {
        lock::forget_picture(home);
        self.lock_picture_gone(settings, home, cx);
    }

    /// The user's picture is no longer kept. One of rosier's is there again.
    fn lock_picture_gone(&mut self, settings: &mut Chosen, home: &Home, cx: &mut Context<Rosier>) {
        let shown = settings.own_background;
        settings.change_alone(|s| s.own_background = false);
        if let Some(page) = self.lock_page_mut() {
            page.forget_own();
        }
        if shown {
            self.lock.show_picture_anew(settings, home);
        }
        cx.notify();
    }
}

impl Rosier {
    /// Notes the keys of every window, also those a text box takes.
    pub(crate) fn watch_keys(cx: &mut Context<Self>) {
        let rosier = cx.weak_entity();
        cx.intercept_keystrokes(move |_, _, app| note_use(&rosier, app)).detach();
    }

    /// Counts the time until rosier locks by itself from now. Returns whether
    /// that was over already, and locked it.
    pub(crate) fn used(&mut self, cx: &mut Context<Self>) -> bool {
        let locked = self.lock_when_left(cx);
        self.base.input.used();
        locked
    }

    /// Locks once nobody has used rosier for as long as the settings say.
    /// Returns whether it did.
    pub(crate) fn lock_when_left(&mut self, cx: &mut Context<Self>) -> bool {
        let after = Duration::from_secs(60 * u64::from(self.base.settings.lock_after));
        // None is a clock that was put back.
        let left = self.base.input.unused_for();
        if after.is_zero() || self.shell.lock.covers() || left.is_none() {
            self.base.input.used();
            return false;
        }
        if left.is_some_and(|left| left < after) {
            return false;
        }
        self.lock(cx);
        self.shell.lock.covers()
    }

    /// Locks the window (Q), from the library, the player or picture in
    /// picture. What is open stays as it is behind the picture.
    pub(crate) fn lock(&mut self, cx: &mut Context<Self>) {
        // The first screen has nothing to hide, unless picture in picture or the
        // board is open over it.
        let bare = self.base.nav.onboarding() && !self.viewer.pip.is_open() && !self.boards.stand.is_open();
        if self.shell.lock.covers() || bare {
            return;
        }
        self.shell.lock.read_password_again(&self.base.home);
        self.viewer.panes.note_video_places(&mut self.base.lib, &mut self.base.record);
        // Paused, not only held: nothing starts by itself, with its sound,
        // when the window is unlocked.
        self.viewer.panes.pause_all();
        self.close_menus();
        self.viewer.magnifier.close(cx);
        self.boards.carried.drop_all();
        // The button let go over the lock screen is not heard.
        self.viewer.controls.let_go_of_slider();
        self.viewer.controls.let_go_of_interval();
        self.shell.bars.let_go();
        // What was typed in it is not kept.
        self.shell.close_password_dialog(&mut self.base.window, cx);
        self.browser
            .tile_player(&self.base.lib, &self.base.settings, &self.base.nav, &self.base.window, &self.base.pictures)
            .hover(None, (0, 0), cx);
        self.shell.lock.start(&self.base.settings, &mut self.base.window, &self.base.home, cx);
        self.board_place().hide(cx);
        if let Some(pip) = self.viewer.pip.take() {
            let me = cx.entity();
            cx.defer(move |app| {
                let at = pip.update(app, |_, window, _| {
                    let at = window.bounds();
                    window.remove_window();
                    at
                });
                me.update(app, |this, _| {
                    this.shell.lock.pip_comes_back(at.ok());
                });
            });
        }
    }

    fn unlock(&mut self, cx: &mut Context<Self>) {
        let Some(locked) = self.shell.lock.screen.take() else { return };
        let Some(unlocked) = self.shell.lock.unlocked() else { return };
        self.viewer.count_slides_anew(&mut self.base);
        self.base.window.give_keys_back();
        if let Some(at) = locked.pip {
            self.viewer.pip.open(&self.viewer.panes, at, unlocked, cx);
        }
        if let Some(on) = self.base.settings.features().boards().filter(|_| locked.board) {
            self.board_place().open(on, cx);
        }
        cx.notify();
    }

    /// Handles a key while the window is locked and the box has not got it.
    pub(crate) fn locked_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.is_held {
            return;
        }
        if ev.keystroke.key == "f11" {
            window.toggle_fullscreen();
        } else if !self.shell.lock.has_password() && is_lock_key(&ev.keystroke) {
            self.unlock(cx);
        } else {
            self.shell.lock.pressed(cx);
        }
    }
}

impl Lock {
    pub(crate) fn render(
        &self,
        focus: &gpui::FocusHandle,
        window: &mut Window,
        cx: &mut Context<Rosier>,
    ) -> AnyElement {
        theme::set_light(false);
        let csd = crate::ui::own_titlebar(window);
        let Some(locked) = &self.screen else { return div().into_any_element() };
        let ask = locked.ask.as_ref().map(|ask| {
            div().absolute().top_0().left_0().size_full().flex().items_center().justify_center().child(
                identified("lock-ask")
                    .occlude()
                    .w(px(300.0))
                    .max_w_full()
                    .p(px(18.0))
                    .rounded(px(theme::R_PANEL))
                    .bg(gpui::rgba(0x1b1b1eeb))
                    .border_1()
                    .border_color(theme::glass_edge())
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(icon(Icon::Lock, 26.0, theme::text()))
                    .child(ask.input.clone())
                    .children(self.password_line(ask.wrong, window)),
            )
        });
        let hint = locked.hint.then(|| {
            div().absolute().bottom(px(48.0)).left_0().w_full().flex().justify_center().child(
                identified("lock-hint")
                    .px_4()
                    .py_2()
                    .rounded_full()
                    .bg(gpui::rgba(0x000000b0))
                    .text_sm()
                    .text_color(theme::text())
                    .child(tf("lock.hint", &[("key", "Q".to_string())])),
            )
        });
        div()
            .id("rosier")
            .track_focus(focus)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, _| this.base.input.key_goes_down(ev)))
            .on_key_down(cx.listener(Rosier::on_key))
            .on_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, _| this.base.input.key_went_up()))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::rgb(0x111113))
            .text_color(theme::text())
            // It has only rosier's name and the window's own buttons.
            .children(csd.then(|| crate::ui::titlebar(window, false, None, None, None, None)))
            .child(
                identified("lock-screen")
                    .relative()
                    .flex_grow_1()
                    .min_h_0()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.shell.lock.pressed(cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| this.shell.lock.pressed(cx)))
                    .children(
                        locked.picture.clone().map(|p| img(p).absolute().size_full().object_fit(ObjectFit::Cover)),
                    )
                    .children(ask)
                    .children(hint),
            )
            .children(
                crate::ui::own_resize_edges(window).then(|| crate::ui::resize_edges(window)).into_iter().flatten(),
            )
            .into_any_element()
    }
}
