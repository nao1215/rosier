//! The lock screen. Q puts a picture (or nothing) over everything and stops
//! what plays. Q again takes it away, or the password when there is one.
//!
//! While it is on, nothing else of the window is drawn, so nothing else hears
//! a press, a drop or a key.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, KeyDownEvent, MouseButton, ObjectFit, RenderImage, Window, div, img,
    prelude::*, px,
};

use crate::app::{Rosier, Screen, now_secs};
use crate::assets::Icon;
use crate::i18n::{t, tf};
use crate::lock::{self, Password};
use crate::render_images::{drop_images, to_render_image};
use crate::theme;
use crate::ui::{icon, identified, round_button};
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
    /// Counts what is to go after a time, so that only the last one's end
    /// does it.
    turn: u32,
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
    pub(crate) fn has_picture(&self) -> bool {
        self.picture.is_some()
    }
}

impl Rosier {
    /// Locks the window (Q), from the library, the player or picture in
    /// picture.
    pub(crate) fn lock(&mut self, cx: &mut Context<Self>) {
        if self.locked.is_some() || self.screen == Screen::Onboarding {
            return;
        }
        self.note_video_places();
        // Paused, not only held: nothing starts by itself, with its sound,
        // when the window is unlocked.
        for p in &mut self.panes {
            p.paused = true;
            if let Some(v) = &p.video {
                v.set_paused(true);
            }
        }
        if let Some(pip) = self.pip.take() {
            cx.defer(move |app| {
                let _ = pip.update(app, |_, window, _| window.remove_window());
            });
        }
        self.close_menus();
        self.close_loupe(cx);
        self.close_settings(cx);
        self.show_help = false;
        self.confirm_remove = None;
        self.hover_tile(None, (0, 0), cx);
        self.start_locked(cx);
    }

    /// Puts the lock screen up. At a start with a password it is there before
    /// anything else.
    pub(crate) fn start_locked(&mut self, cx: &mut Context<Self>) {
        // Read here and now, about 0.03 s: the picture comes with the lock and
        // not after a dark moment that tells there is one.
        let picture = lock::read_picture(&self.db_path).and_then(to_render_image);
        self.locked = Some(Locked { picture, ask: None, hint: false, turn: 0 });
        self.keys_back = true;
        cx.notify();
    }

    fn unlock(&mut self, cx: &mut Context<Self>) {
        let Some(locked) = self.locked.take() else { return };
        drop_images(locked.picture.into_iter().collect(), cx);
        self.count_slides_anew();
        self.keys_back = true;
        cx.notify();
    }

    /// Handles a key while the window is locked and the box has not got it.
    pub(crate) fn locked_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.is_held {
            return;
        }
        match ev.keystroke.key.as_str() {
            "f11" => window.toggle_fullscreen(),
            "q" if self.password.is_none() && !ev.keystroke.modifiers.modified() => self.unlock(cx),
            _ => self.locked_pressed(cx),
        }
    }

    /// Answers a key or a press that does not unlock.
    fn locked_pressed(&mut self, cx: &mut Context<Self>) {
        let asks = self.password.is_some();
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
                let input = cx.new(|cx| SecretInput::new("lock-input", cx));
                input.update(cx, |input, _| input.wants_keys = true);
                let events = cx.subscribe(&input, |this, _, ev, cx| match ev {
                    SecretEvent::Enter => this.try_password(cx),
                    SecretEvent::Leave => this.stop_asking(cx),
                    SecretEvent::Changed => {
                        if let Some(ask) = this.locked.as_mut().and_then(|l| l.ask.as_mut()) {
                            ask.wrong = false;
                        }
                        this.locked_until(ASK, cx);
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
    fn locked_until(&mut self, time: Duration, cx: &mut Context<Self>) {
        let Some(locked) = &mut self.locked else { return };
        locked.turn += 1;
        let turn = locked.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |this, cx| {
                if this.locked.as_ref().is_some_and(|l| l.turn == turn) {
                    this.stop_asking(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn stop_asking(&mut self, cx: &mut Context<Self>) {
        if let Some(locked) = &mut self.locked {
            locked.ask = None;
            locked.hint = false;
            self.keys_back = true;
            cx.notify();
        }
    }

    pub(crate) fn try_password(&mut self, cx: &mut Context<Self>) {
        let Some(ask) = self.locked.as_mut().and_then(|l| l.ask.as_mut()) else { return };
        let given = ask.input.read(cx).text().to_owned();
        if ask.checking || given.is_empty() {
            return;
        }
        ask.checking = true;
        self.check_password(given, cx, |this, right, cx| {
            if right == Some(true) {
                return this.unlock(cx);
            }
            if let Some(ask) = this.locked.as_mut().and_then(|l| l.ask.as_mut()) {
                ask.checking = false;
                ask.wrong = right == Some(false);
                ask.input.update(cx, |input, cx| {
                    input.clear(cx);
                    input.wrong = true;
                });
            }
            this.locked_until(ASK, cx);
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
        let Some(password) = self.password.clone().filter(|_| self.lock_wait() == 0) else {
            return then(self, None, cx);
        };
        cx.spawn(async move |this, cx| {
            let right = cx.background_executor().spawn(async move { password.is(&given) }).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(password) = &mut this.password {
                    password.answered(right, now_secs() as u64);
                    if let Err(e) = lock::write(&this.db_path, Some(password)) {
                        log::warn!("keeping the count of wrong passwords: {e:#}");
                    }
                }
                this.count_down(cx);
                then(this, Some(right), cx);
            });
        })
        .detach();
    }

    /// Seconds until the next password is taken.
    pub(crate) fn lock_wait(&self) -> u64 {
        self.password.as_ref().map_or(0, |p| p.wait(now_secs() as u64))
    }

    /// Draws anew each second while the next password has to wait.
    fn count_down(&mut self, cx: &mut Context<Self>) {
        if self.lock_wait() == 0 {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let left = this.update(cx, |this, cx| {
                    cx.notify();
                    this.lock_wait()
                });
                if !left.is_ok_and(|left| left > 0) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Keeps `password` from now on, or none.
    pub(crate) fn set_password(&mut self, password: Option<Password>) -> anyhow::Result<()> {
        lock::write(&self.db_path, password.as_ref())?;
        self.password = password;
        Ok(())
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

    pub(crate) fn render_locked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        theme::set_light(false);
        let csd = crate::ui::own_titlebar(window);
        let Some(locked) = &self.locked else { return div().into_any_element() };
        let [r, g, b] = lock::PLAIN;
        let plain = gpui::rgb(u32::from_be_bytes([0, r, g, b]));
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
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(div().flex_1().min_w_0().child(ask.input.clone()))
                            .child(
                                round_button("lock-go", 32.0)
                                    .hover(|s| s.bg(theme::raised_hover()))
                                    .child(icon(Icon::Chevron, 18.0, theme::accent()))
                                    .on_click(cx.listener(|this, _, _, cx| this.try_password(cx))),
                            ),
                    )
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
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(plain)
            .text_color(theme::text())
            .children(csd.then(|| crate::ui::titlebar_alone(window)))
            .child(
                identified("lock-screen")
                    .relative()
                    .flex_grow_1()
                    .min_h_0()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.locked_pressed(cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| this.locked_pressed(cx)))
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
