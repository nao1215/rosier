//! What the tests look at behind the methods of `Shell`.

use super::lock_screen::Locked;
use super::settings::SettingsWindow;
use super::{Bar, Password, Shell};

impl Shell {
    pub(crate) fn settings(&self) -> Option<&SettingsWindow> {
        self.settings_window.as_ref()
    }

    pub(crate) fn settings_mut(&mut self) -> Option<&mut SettingsWindow> {
        self.settings_window.as_mut()
    }

    pub(crate) fn lock(&self) -> Option<&Locked> {
        self.locked.as_ref()
    }

    pub(crate) fn password(&self) -> Option<&Password> {
        self.password.as_ref()
    }

    pub(crate) fn scroll_drag(&self) -> Option<(Bar, f32)> {
        self.scroll_drag
    }

    pub(crate) fn open_help(&mut self) {
        self.show_help = true;
    }

    pub(crate) fn open_more(&mut self) {
        self.top_more = true;
    }
}
