//! What is open over the screen, such as menus, dialogs and the lock.
//!
//! Nothing outside sees the fields. Others ask what is open and have it opened or closed.

use crate::library::{Library, Source};
use crate::ui_scrollbar::Bars;

mod folder_menu;
pub(crate) mod help;
pub(crate) mod lock_screen;
mod menus;
#[cfg(test)]
mod probe;
mod remove;
pub(crate) mod settings;

pub(crate) use folder_menu::FolderMenu;
pub(crate) use lock_screen::Lock;
pub(crate) use menus::{Filter, Menus, Open, Over};

pub(crate) struct Shell {
    /// Whether the shortcut sheet (?) is open.
    show_help: bool,
    /// Where the shortcut sheet is scrolled to (the keys scroll it too).
    help_scroll: gpui::ScrollHandle,
    /// The settings window, while it is open.
    settings_window: Option<settings::SettingsWindow>,
    /// The source folder the remove dialog asks about.
    confirm_remove: Option<Source>,
    pub(crate) menus: Menus,
    pub(crate) bars: Bars,
    pub(crate) lock: Lock,
}

impl Shell {
    pub(crate) fn new() -> Self {
        Self {
            show_help: false,
            help_scroll: gpui::ScrollHandle::new(),
            settings_window: None,
            confirm_remove: None,
            menus: Menus::default(),
            bars: Bars::default(),
            lock: Lock::default(),
        }
    }

    /// Asks whether folder `of` is to be taken out of the library.
    pub(crate) fn ask_to_remove(&mut self, of: Source) {
        self.confirm_remove = Some(of);
    }

    /// The library has other folders now. What was asked about one that went is not asked about
    /// the next, which may have its number.
    pub(crate) fn follow_folders(&mut self, lib: &Library) {
        self.confirm_remove.take_if(|of| lib.source(of.id).is_none_or(|now| now.path != of.path));
    }

    /// Whether that is being asked.
    pub(crate) fn asks_to_remove(&self) -> bool {
        self.confirm_remove.is_some()
    }

    pub(crate) fn help_open(&self) -> bool {
        self.show_help
    }

    pub(crate) fn close_help(&mut self) {
        self.show_help = false;
    }

    pub(crate) fn settings_open(&self) -> bool {
        self.settings_window.is_some()
    }

    /// Whether the settings still read what they show.
    #[cfg(feature = "devtools")]
    pub(crate) fn settings_loading(&self) -> bool {
        self.settings_window.as_ref().is_some_and(|w| w.loading())
    }

    /// Whether a dialog covers the window: the shortcuts, the settings or
    /// the question before a folder is taken out.
    pub(crate) fn dialog_open(&self) -> bool {
        self.show_help || self.settings_window.is_some() || self.confirm_remove.is_some()
    }
}
