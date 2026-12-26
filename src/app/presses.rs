//! Presses and drops that gpui gives to the wrong element, or to none.

use gpui::Context;

use super::{Rosier, Screen};

/// What a click can take away from under the pointer, or bring there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct OnScreen {
    screen: Screen,
    /// Of each pane, whether it is empty.
    panes: Vec<bool>,
    side_by_side: bool,
    /// The dialogs and menus that are open.
    open: [bool; 9],
    settings: Option<crate::ui_settings::Shown>,
    /// The rows of the recently opened.
    recent: usize,
}

impl Rosier {
    pub(crate) fn on_screen(&self) -> OnScreen {
        OnScreen {
            screen: self.screen,
            panes: self.panes.iter().map(|p| p.source.is_none()).collect(),
            side_by_side: self.split_side,
            open: [
                self.show_help,
                self.confirm_remove.is_some(),
                self.folder_menu.is_some(),
                self.filter_menu.is_some(),
                self.recent_menu.is_some(),
                self.layout_open,
                self.top_more,
                self.pane_menu.is_some(),
                self.show_info,
            ],
            settings: self.settings_window.as_ref().map(|w| w.shown()),
            recent: self.recent.as_ref().map_or(0, |row| row.items.len()),
        }
    }

    /// Listens over the whole window for the second press of a double click and
    /// drops it when the first changed what is on screen.
    ///
    /// It fell on what came up there. A double click on "Choose from library"
    /// also opened the tile in the middle of the library, and one on a menu's
    /// row made the pane under the menu full screen.
    pub(super) fn second_press(&self, cx: &mut Context<Self>) -> impl gpui::IntoElement + use<> {
        use gpui::Styled as _;
        let view = cx.entity().downgrade();
        gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, _, app| {
                    if phase != gpui::DispatchPhase::Capture || ev.button != gpui::MouseButton::Left {
                        return;
                    }
                    let dropped = view.update(app, |this, _| {
                        if ev.click_count < 2 {
                            this.recent_clicked = None;
                            this.pressed_on = Some(this.on_screen());
                        }
                        ev.click_count >= 2
                            && this.pressed_on.as_ref().is_some_and(|before| *before != this.on_screen())
                    });
                    if dropped.unwrap_or(false) {
                        app.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// Listens over the whole window for files dragged in from outside after a
    /// key, and sends their move again as the mouse's.
    ///
    /// gpui takes the pointer to be over nothing from a key until the mouse
    /// moves, and does not count such a drag as moving it, so the files dropped
    /// were lost.
    pub(super) fn files_after_a_key(&self) -> impl gpui::IntoElement + use<> {
        use gpui::Styled as _;
        gpui::canvas(
            |_, _, _| {},
            |_, _, window, _| {
                window.on_mouse_event(|ev: &gpui::MouseMoveEvent, phase, window, app| {
                    if phase == gpui::DispatchPhase::Capture
                        && app.has_active_drag()
                        && window.last_input_was_keyboard()
                    {
                        let ev = ev.clone();
                        window.defer(app, move |window, app| {
                            window.dispatch_event(gpui::PlatformInput::MouseMove(ev), app);
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
}
