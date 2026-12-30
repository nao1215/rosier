//! What the tests look at behind the methods of `Shell`.

use super::Shell;
use super::settings::SettingsWindow;

impl Shell {
    pub(crate) fn settings(&self) -> Option<&SettingsWindow> {
        self.settings_window.as_ref()
    }

    pub(crate) fn settings_mut(&mut self) -> Option<&mut SettingsWindow> {
        self.settings_window.as_mut()
    }

    pub(crate) fn open_help(&mut self) {
        self.show_help = true;
    }
}
