//! Presses and drops that gpui gives to the wrong element, or to none.

use gpui::Context;

use super::Rosier;
use crate::navigation::Screen;
use crate::shell::Open;

/// What a click can take away from under the pointer, or bring there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct OnScreen {
    screen: Screen,
    /// Of each pane, whether it is empty.
    panes: Vec<bool>,
    side_by_side: bool,
    /// The dialogs and menus that are open.
    open: Open,
    /// Those over the panes, and the menu of a recently opened item.
    over_panes: ([bool; 3], bool),
    details: bool,
    /// Which of the tags and the kept searches are open.
    lists: [bool; 3],
    /// The rows of the recently opened.
    recent: usize,
}

impl Rosier {
    fn on_screen(&self) -> OnScreen {
        OnScreen {
            screen: self.base.nav.screen(),
            panes: self.viewer.panes.iter().map(|p| p.source.is_none()).collect(),
            side_by_side: self.viewer.look().side_by_side,
            open: self.shell.open_now(),
            over_panes: (self.viewer.controls.open_now(), self.viewer.recent.menu_open()),
            details: self.viewer.details.info_open(),
            lists: self.browser.open_now(&self.base.tagging),
            recent: self.viewer.recent.len(),
        }
    }
}

/// Listens over the whole window for the second press of a double click and
/// drops it when the first changed what is on screen.
///
/// It fell on what came up there. A double click on "Choose from library"
/// also opened the tile in the middle of the library, and one on a menu's
/// row made the pane under the menu full screen.
pub(crate) fn second_press(cx: &mut Context<crate::app::Rosier>) -> impl gpui::IntoElement + use<> {
    let view = cx.entity().downgrade();
    crate::ui::on_window(move |window| {
        window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, _, app| {
            if phase != gpui::DispatchPhase::Capture || ev.button != gpui::MouseButton::Left {
                return;
            }
            let dropped = view.update(app, |this, _| {
                if ev.click_count < 2 {
                    this.viewer.recent.forget_click();
                    this.base.input.click_begins(this.on_screen());
                }
                ev.click_count >= 2 && this.base.input.began_elsewhere(&this.on_screen())
            });
            if dropped.unwrap_or(false) {
                app.stop_propagation();
            }
        });
    })
}
