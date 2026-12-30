//! The lock screen. Q puts a picture over everything and stops
//! what plays. Q again takes it away, or the password when there is one.
//!
//! While it is on, nothing else of the window is drawn, so nothing else hears
//! a press, a drop or a key.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, DispatchPhase, Entity, KeyDownEvent, MouseButton, ObjectFit,
    RenderImage, WeakEntity, Window, div, img, prelude::*, px,
};

use crate::app::{Rosier, Screen, now_secs};
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::jobs;
use crate::lock::{self, Password};
use crate::render_images::{drop_images, to_render_image};
use crate::theme;
use crate::ui::{icon, identified};
use crate::ui_secret::{SecretEvent, SecretInput};

/// How long the line about Q stays.
const HINT: Duration = Duration::from_secs(3);
/// How long the box stays without a key.
const ASK: Duration = Duration::from_secs(10);

pub(crate) struct Locked {
    picture: Option<Arc<RenderImage>>,
    /// The box for the password is open.
    pub(crate) ask: Option<Ask>,
    /// The line about Q shows.
    pub(crate) hint: bool,
    /// Takes the line or the box away after a time. Another in its place, or
    /// the end of the lock, stops it.
    timer: Option<gpui::Task<()>>,
    /// Picture in picture was open, at this place if it is known, and opens
    /// again with the window.
    pub(super) pip: Option<Option<gpui::Bounds<gpui::Pixels>>>,
    /// The board was open, and opens again with the window.
    pub(super) board: bool,
}

pub(crate) struct Ask {
    pub(crate) input: Entity<SecretInput>,
    /// What was given last was not the password.
    pub(crate) wrong: bool,
    checking: bool,
    _events: gpui::Subscription,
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

impl crate::shell::Shell {
    fn stop_asking(&mut self, cx: &mut Context<Rosier>) {
        if let Some(locked) = &mut self.locked {
            locked.ask = None;
            locked.hint = false;
            self.give_keys_back();
            cx.notify();
        }
    }

    /// The line under a box of the password: why the last was not taken, or
    /// that Caps Lock is on.
    pub(crate) fn password_line(&self, wrong: bool, window: &Window) -> Option<AnyElement> {
        let wait = self.lock_wait();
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
}

impl crate::shell::Shell {
    /// Answers a key or a press that does not unlock.
    fn locked_pressed(&mut self, cx: &mut Context<Rosier>) {
        let asks = self.has_password();
        let Some(locked) = &mut self.locked else { return };
        if !asks {
            locked.hint = true;
            return self.locked_until(HINT, cx);
        }
        match &locked.ask {
            Some(ask) => ask.input.update(cx, |input, cx| {
                input.wants_keys = true;
                cx.notify();
            }),
            None => {
                let input = cx.new(|cx| SecretInput::new("lock-input", cx).with_go("lock-go"));
                input.update(cx, |input, _| input.wants_keys = true);
                let events = cx.subscribe(&input, |this, _, ev, cx| match ev {
                    SecretEvent::Enter => this.try_password(cx),
                    SecretEvent::Leave => this.shell.stop_asking(cx),
                    SecretEvent::Changed => {
                        if let Some(ask) = this.shell.locked.as_mut().and_then(|l| l.ask.as_mut()) {
                            ask.wrong = false;
                        }
                        this.shell.locked_until(ASK, cx);
                    }
                    SecretEvent::Next(_) => {}
                });
                locked.ask = Some(Ask { input, wrong: false, checking: false, _events: events });
            }
        }
        self.locked_until(ASK, cx);
    }

    /// Takes the line and the box away after `time`, unless this is called
    /// again before.
    fn locked_until(&mut self, time: Duration, cx: &mut Context<Rosier>) {
        let Some(locked) = &mut self.locked else { return };
        locked.timer = Some(jobs::clock(cx, time, |this: &mut crate::app::Rosier, cx| {
            this.shell.stop_asking(cx);
            None
        }));
        cx.notify();
    }

    /// Draws anew each second while the next password has to wait.
    fn count_down(&mut self, cx: &mut Context<Rosier>) {
        if self.lock_wait() == 0 {
            return;
        }
        const EVERY: Duration = Duration::from_secs(1);
        jobs::repeat(cx, EVERY, |this: &mut crate::app::Rosier, cx| {
            cx.notify();
            (this.shell.lock_wait() > 0).then_some(EVERY)
        });
    }
}

impl crate::app::Base {
    fn lock_picture(&self) -> Option<Arc<RenderImage>> {
        let s = &self.settings;
        lock::screen(self.saver.db_path(), s.own_background, s.background).and_then(to_render_image)
    }
}

impl crate::shell::Shell {
    /// Puts the lock screen up. At a start with a password it is there before
    /// anything else.
    pub(crate) fn start_locked(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        // Read here and now, about 0.03 s: the picture comes with the lock and
        // not after a dark moment that tells there is one.
        let picture = base.lock_picture();
        self.locked = Some(Locked { picture, ask: None, hint: false, timer: None, pip: None, board: false });
        self.give_keys_back();
        self.check_lock_picture(base, cx);
        cx.notify();
    }

    /// Takes the user's picture away once the file it was made from is deleted.
    pub(crate) fn check_lock_picture(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        let (pick, db_path) = (self.lock_pick, base.saver.db_path().clone());
        jobs::run(cx, async move { lock::origin_gone(&db_path) }, move |this, gone, cx| {
            // Unless another was picked meanwhile.
            if gone && this.shell.lock_pick == pick {
                this.shell.remove_lock_picture(&mut this.base, cx);
            }
        });
    }

    /// Takes the user's picture away. One of rosier's is there again.
    pub(crate) fn remove_lock_picture(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        lock::forget_picture(base.saver.db_path());
        let shown = std::mem::take(&mut base.settings.own_background);
        self.forget_own_preview(cx);
        if shown && self.is_locked() {
            let picture = base.lock_picture();
            let before = self.locked.as_mut().and_then(|l| std::mem::replace(&mut l.picture, picture));
            drop_images(before.into_iter().collect(), cx);
        }
        cx.notify();
    }

    /// Keeps `password` from now on, or none.
    pub(crate) fn set_password(
        &mut self,
        base: &mut crate::app::Base,
        password: Option<Password>,
    ) -> anyhow::Result<()> {
        lock::write(base.saver.db_path(), password.as_ref())?;
        self.keep_password(password);
        Ok(())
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
        if after.is_zero() || self.shell.is_locked() || left.is_none() {
            self.base.input.used();
            return false;
        }
        if left.is_some_and(|left| left < after) {
            return false;
        }
        self.lock(cx);
        self.shell.is_locked()
    }

    /// Locks the window (Q), from the library, the player or picture in
    /// picture. What is open stays as it is behind the picture.
    pub(crate) fn lock(&mut self, cx: &mut Context<Self>) {
        // The first screen has nothing to hide, unless picture in picture or the
        // board is open over it.
        let bare = self.base.screen == Screen::Onboarding && !self.viewer.has_pip() && !self.boards.board_open();
        if self.shell.is_locked() || bare {
            return;
        }
        self.shell.read_password_again(self.base.saver.db_path());
        self.viewer.note_video_places(&mut self.base);
        // Paused, not only held: nothing starts by itself, with its sound,
        // when the window is unlocked.
        self.viewer.pause_all();
        self.close_menus();
        self.viewer.close_loupe(cx);
        self.boards.drop_dragged_tiles();
        // The button let go over the lock screen is not heard.
        self.viewer.let_go_of_slider();
        self.viewer.let_go_of_interval();
        self.shell.let_go_of_bar();
        // What was typed in it is not kept.
        self.shell.close_password_dialog(cx);
        self.hover_tile(None, (0, 0), cx);
        self.shell.start_locked(&mut self.base, cx);
        self.hide_board(cx);
        if let Some(pip) = self.viewer.take_pip() {
            let me = cx.entity();
            cx.defer(move |app| {
                let at = pip.update(app, |_, window, _| {
                    let at = window.bounds();
                    window.remove_window();
                    at
                });
                me.update(app, |this, _| {
                    this.shell.pip_comes_back(at.ok());
                });
            });
        }
    }

    fn unlock(&mut self, cx: &mut Context<Self>) {
        let Some(locked) = self.shell.locked.take() else { return };
        drop_images(locked.picture.into_iter().collect(), cx);
        self.viewer.count_slides_anew(&mut self.base);
        self.shell.give_keys_back();
        if let Some(at) = locked.pip {
            self.viewer.open_pip(at, cx);
        }
        if locked.board {
            self.open_board(cx);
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
        } else if !self.shell.has_password() && is_lock_key(&ev.keystroke) {
            self.unlock(cx);
        } else {
            self.shell.locked_pressed(cx);
        }
    }

    fn try_password(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.shell.locked.as_mut().and_then(|l| l.ask.as_mut()) else { return };
        let given = ask.input.read(cx).text().to_owned();
        if ask.checking {
            return;
        }
        if given.is_empty() {
            ask.input.update(cx, |input, cx| input.refuse(cx));
            return self.shell.locked_until(ASK, cx);
        }
        ask.checking = true;
        self.check_password(given, cx, |this, right, cx| {
            if right == Some(true) {
                return this.unlock(cx);
            }
            if let Some(ask) = this.shell.locked.as_mut().and_then(|l| l.ask.as_mut()) {
                ask.checking = false;
                ask.wrong = right == Some(false);
                ask.input.update(cx, |input, cx| {
                    input.clear(cx);
                    input.refuse(cx);
                });
            }
            this.shell.locked_until(ASK, cx);
        });
    }

    /// Looks in the background whether `given` is the password, and notes the
    /// answer. `then` gets None when it has to wait first (see `lock_wait`).
    pub(crate) fn check_password(
        &mut self,
        given: String,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Option<bool>, &mut Context<Self>) + 'static,
    ) {
        let db_path = self.base.saver.db_path().clone();
        let now = now_secs() as u64;
        jobs::run(cx, async move { lock::answer(&db_path, &given, now) }, |this: &mut Self, (password, right), cx| {
            this.shell.keep_password(password);
            this.shell.count_down(cx);
            then(this, right, cx);
        });
    }

    pub(crate) fn render_locked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        theme::set_light(false);
        let csd = crate::ui::own_titlebar(window);
        let Some(locked) = &self.shell.locked else { return div().into_any_element() };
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
                    .children(self.shell.password_line(ask.wrong, window)),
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
            .track_focus(self.base.window.focus())
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, _| this.base.input.key_goes_down(ev)))
            .on_key_down(cx.listener(Self::on_key))
            .on_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, _| this.base.input.key_went_up()))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::rgb(0x111113))
            .text_color(theme::text())
            .children(csd.then(|| crate::ui::titlebar_alone(window)))
            .child(
                identified("lock-screen")
                    .relative()
                    .flex_grow_1()
                    .min_h_0()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.shell.locked_pressed(cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| this.shell.locked_pressed(cx)))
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

impl super::Shell {
    /// Seconds until the next password is taken.
    pub(crate) fn lock_wait(&self) -> u64 {
        self.password.as_ref().map_or(0, |p| p.wait(now_secs() as u64))
    }
}
