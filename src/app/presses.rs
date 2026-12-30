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
    open: [bool; 12],
    settings: Option<crate::ui_settings::Shown>,
    /// The rows of the recently opened.
    recent: usize,
}

impl Rosier {
    fn on_screen(&self) -> OnScreen {
        OnScreen {
            screen: self.screen,
            panes: self.viewer.panes.iter().map(|p| p.source.is_none()).collect(),
            side_by_side: self.viewer.split_side,
            open: [
                self.shell.show_help,
                self.shell.confirm_remove.is_some(),
                self.shell.folder_menu.is_some(),
                self.shell.filter_menu.is_some(),
                self.shell.recent_menu.is_some(),
                self.shell.layout_open,
                self.shell.top_more,
                self.shell.pane_menu.is_some(),
                self.viewer.show_info,
                self.browser.tagging.open.is_some(),
                self.browser.tagging.menu.is_some(),
                self.browser.keeping.open || self.browser.keeping.writing.is_some(),
            ],
            settings: self.shell.settings_window.as_ref().map(|w| w.shown()),
            recent: self.viewer.recent.as_ref().map_or(0, |row| row.items.len()),
        }
    }

    /// Listens over the whole window for the second press of a double click and
    /// drops it when the first changed what is on screen.
    ///
    /// It fell on what came up there. A double click on "Choose from library"
    /// also opened the tile in the middle of the library, and one on a menu's
    /// row made the pane under the menu full screen.
    pub(super) fn second_press(&self, cx: &mut Context<Self>) -> impl gpui::IntoElement + use<> {
        let view = cx.entity().downgrade();
        crate::ui::on_window(move |window| {
            window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, _, app| {
                if phase != gpui::DispatchPhase::Capture || ev.button != gpui::MouseButton::Left {
                    return;
                }
                let dropped = view.update(app, |this, _| {
                    if ev.click_count < 2 {
                        this.viewer.recent_clicked = None;
                        this.input.pressed_on = Some(this.on_screen());
                    }
                    ev.click_count >= 2
                        && this.input.pressed_on.as_ref().is_some_and(|before| *before != this.on_screen())
                });
                if dropped.unwrap_or(false) {
                    app.stop_propagation();
                }
            });
        })
    }
}
