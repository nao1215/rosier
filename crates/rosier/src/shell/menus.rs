//! The menus, with which are open and what closes them.

use super::{FolderMenu, Shell, settings};

/// A button of the library that has a menu of filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    Kind,
    Orientation,
}

/// What lies over the screen, from the top down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Over {
    /// The question before a folder is taken out.
    Remove,
    Help,
    /// The menu of a folder in the sidebar.
    Folder,
    /// The list of tags, or the menu of one.
    Tags,
    /// Any other menu.
    Menu,
    Nothing,
}

/// Which dialogs and menus are open, to tell whether that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Open {
    help: bool,
    remove: bool,
    folder: bool,
    filter: bool,
    settings: Option<settings::Shown>,
}

impl Shell {
    pub(crate) fn open_now(&self) -> Open {
        Open {
            help: self.show_help,
            remove: self.confirm_remove.is_some(),
            folder: self.menus.folder_menu.is_some(),
            filter: self.menus.filter_menu.is_some(),
            settings: self.settings_window.as_ref().map(|w| w.shown()),
        }
    }

    /// What lies over the screen and has the keys, the topmost of it. `tags` tells whether the
    /// tags or a menu of theirs are open, `menu` whether any menu is.
    pub(crate) fn over(&self, tags: bool, menu: bool) -> Over {
        if self.confirm_remove.is_some() {
            Over::Remove
        } else if self.show_help {
            Over::Help
        } else if self.menus.folder_menu.is_some() {
            Over::Folder
        } else if tags {
            Over::Tags
        } else if menu {
            Over::Menu
        } else {
            Over::Nothing
        }
    }

    /// What is open, for the log of a key.
    pub(crate) fn in_words(&self) -> String {
        format!(
            "help {} settings {} remove {}",
            self.show_help,
            self.settings_window.is_some(),
            self.confirm_remove.is_some()
        )
    }
}

/// The menus of the library screen.
#[derive(Default)]
pub(crate) struct Menus {
    /// The menu of one of the filter buttons.
    filter_menu: Option<Filter>,
    /// The menu of a sidebar folder.
    pub(super) folder_menu: Option<FolderMenu>,
}

impl Menus {
    /// Whether a menu that has the keys is open.
    pub(crate) fn any_open(&self) -> bool {
        self.folder_menu.is_some() || self.filter_menu.is_some()
    }

    pub(crate) fn close_all(&mut self) {
        (self.folder_menu, self.filter_menu) = (None, None);
    }

    pub(crate) fn filter_menu(&self) -> Option<Filter> {
        self.filter_menu
    }

    pub(crate) fn open_filter_menu(&mut self, filter: Filter) {
        self.filter_menu = Some(filter);
    }

    pub(crate) fn close_filter_menu(&mut self) {
        self.filter_menu = None;
    }
}
