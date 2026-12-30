//! A one-line box for a password. It shows dots, and the characters while its
//! eye is on.
//!
//! It takes the keys themselves, not text from the system's input method, which
//! shows what is composed. A box without that text leaves the input method off,
//! so a password comes in the same whether Japanese was being typed or not.
//! Editing is at the end alone, as nobody sees the middle.

use gpui::{
    AnimationExt as _, ClickEvent, Context, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, SharedString, Window,
    div, prelude::*, px,
};

use crate::assets::Icon;
use crate::lock;
use crate::theme;
use crate::ui::{DrawnAs as _, icon, identified, round_button};

/// How long the box shakes, how far, and how many times to and fro.
const SHAKE: std::time::Duration = std::time::Duration::from_millis(400);
const SHAKE_PX: f32 = 8.0;
const SHAKES: f32 = 3.0;

/// How far to the right the box is, `t` (0 to 1) of the way through a shake. It
/// starts and ends in its place.
fn shaken(t: f32) -> f32 {
    (t * SHAKES * std::f32::consts::TAU).sin() * SHAKE_PX * (1.0 - t)
}

pub(crate) enum SecretEvent {
    Changed,
    Enter,
    /// Esc.
    Leave,
    /// Tab, and Shift+Tab when true.
    Next(bool),
}

pub(crate) struct SecretInput {
    id: &'static str,
    focus: FocusHandle,
    text: String,
    shown: bool,
    /// All of it is selected, so that typing replaces it.
    all: bool,
    /// The edge says that what was in it was not taken.
    wrong: bool,
    /// How often that was. Each time has the box shake.
    pub(crate) refused: usize,
    /// Takes the keys the next time it is drawn.
    pub(crate) wants_keys: bool,
    /// The id of an arrow at its end that does what Enter does.
    go: Option<&'static str>,
}

impl EventEmitter<SecretEvent> for SecretInput {}

impl SecretInput {
    pub(crate) fn new(id: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            id,
            focus: cx.focus_handle(),
            text: String::new(),
            shown: false,
            all: false,
            wrong: false,
            refused: 0,
            wants_keys: false,
            go: None,
        }
    }

    pub(crate) fn with_go(self, id: &'static str) -> Self {
        Self { go: Some(id), ..self }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.text.clear();
        self.all = false;
        cx.notify();
    }

    /// Says that what was given is not taken, with a red edge and a shake.
    pub(crate) fn refuse(&mut self, cx: &mut Context<Self>) {
        self.wrong = true;
        self.refused += 1;
        cx.notify();
    }

    fn type_in(&mut self, text: &str, cx: &mut Context<Self>) {
        if text.is_empty() || !text.chars().all(lock::usable) {
            return;
        }
        if std::mem::take(&mut self.all) {
            self.text.clear();
        }
        let room = lock::MAX_LEN.saturating_sub(self.text.len());
        self.text.extend(text.chars().take(room));
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.wrong = false;
        cx.emit(SecretEvent::Changed);
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mods = &ev.keystroke.modifiers;
        let shortcut = crate::keys::shortcut(mods);
        match ev.keystroke.key.as_str() {
            "enter" if !ev.is_held => cx.emit(SecretEvent::Enter),
            "escape" if !ev.is_held => cx.emit(SecretEvent::Leave),
            "tab" => cx.emit(SecretEvent::Next(mods.shift)),
            "backspace" | "delete" => {
                if std::mem::take(&mut self.all) || shortcut {
                    self.text.clear();
                } else {
                    self.text.pop();
                }
                self.changed(cx);
            }
            "a" if shortcut => {
                self.all = !self.text.is_empty();
                cx.notify();
            }
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.type_in(text.trim_end_matches(['\r', '\n']), cx);
                }
            }
            // The full screen key is the window's.
            "f11" => return,
            _ if !types(mods, cfg!(target_os = "macos")) => {}
            _ => {
                if let Some(text) = ev.keystroke.key_char.clone() {
                    self.type_in(&text, cx);
                }
            }
        }
        cx.stop_propagation();
    }
}

/// Whether a key pressed with `mods` types what is on it.
///
/// Some keyboards need AltGr for @ or {, which may come as Control and Alt, and
/// on a Mac they need Option.
fn types(mods: &gpui::Modifiers, mac: bool) -> bool {
    !mods.platform && if mac { !mods.control } else { mods.control == mods.alt }
}

impl Render for SecretInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.wants_keys) {
            window.focus(&self.focus, cx);
            // The box that had the keys may be drawn already, with its cursor.
            cx.defer_in(window, |_, _, cx| cx.notify());
        }
        let focused = self.focus.is_focused(window);
        let text = if self.shown { self.text.clone() } else { "•".repeat(self.text.len()) };
        let edge = match (self.wrong, focused) {
            (true, _) => theme::danger(),
            (false, true) => theme::accent(),
            (false, false) => theme::line(),
        };
        let name = self.id;
        let cursor = (focused && !self.all).then(|| {
            div().drawn_as(move || format!("{name}-cursor")).flex_none().w(px(1.5)).h(px(18.0)).bg(theme::accent())
        });
        let eye = SharedString::from(format!("{}-eye", self.id));
        let field = identified(self.id)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }),
            )
            .h(px(36.0))
            .w_full()
            .pl(px(11.0))
            .pr(px(5.0))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .rounded(px(theme::RADIUS))
            .border_1()
            .border_color(edge)
            .bg(theme::sunken())
            .text_sm()
            .text_color(theme::text())
            .cursor(gpui::CursorStyle::IBeam)
            .child(
                // As wide as the text until that fills the box. From there the
                // end stays in view and the start goes out on the left.
                div().flex_1().min_w_0().flex().flex_row().child(
                    div()
                        .max_w_full()
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .child(
                            div()
                                .drawn_as(move || format!("{name}-text"))
                                .flex_none()
                                .whitespace_nowrap()
                                .when(self.all, |d| d.bg(theme::accent_soft()))
                                .child(text),
                        )
                        .children(cursor),
                ),
            )
            .child(
                // It says how the password is now: open while it can be read.
                round_button(eye, 26.0)
                    .hover(|s| s.bg(theme::raised_hover()))
                    .child(icon(if self.shown { Icon::Eye } else { Icon::EyeOff }, 15.0, theme::text_dim()))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.shown ^= true;
                        cx.notify();
                    })),
            )
            .children(self.go.map(|id| {
                round_button(id, 26.0)
                    .hover(|s| s.bg(theme::raised_hover()))
                    .child(icon(Icon::Chevron, 16.0, theme::accent()))
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(SecretEvent::Enter)))
            }));
        if self.refused == 0 {
            return field.into_any_element();
        }
        // Another name for each time, so that it starts anew.
        let shake = SharedString::from(format!("{name}-shake-{}", self.refused));
        field
            .relative()
            .with_animation(shake, gpui::Animation::new(SHAKE), |d, t| d.left(px(shaken(t))))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use gpui::Modifiers;

    #[test]
    fn a_shake_goes_both_ways_and_ends_where_it_began() {
        let all: Vec<f32> = (0..=100).map(|k| super::shaken(k as f32 / 100.0)).collect();
        assert!(all[0].abs() < 0.01 && all[100].abs() < 0.01);
        assert!(all.iter().any(|x| *x > 5.0) && all.iter().any(|x| *x < -5.0));
    }

    #[test]
    fn a_password_can_have_what_needs_altgr_or_option() {
        let with = |control, alt, platform| Modifiers { control, alt, platform, ..Default::default() };
        for (mods, mac, elsewhere) in [
            (with(false, false, false), true, true),
            (with(false, true, false), true, false),
            (with(true, true, false), false, true),
            (with(true, false, false), false, false),
            (with(false, false, true), false, false),
        ] {
            assert_eq!((super::types(&mods, true), super::types(&mods, false)), (mac, elsewhere), "{mods:?}");
        }
    }
}
