//! The menus, with which are open and what closes them.

use std::path::{Path, PathBuf};

use gpui::{Pixels, Point};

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
    recent: bool,
    layouts: bool,
    more: bool,
    settings: Option<settings::Shown>,
}

impl Shell {
    pub(crate) fn open_now(&self) -> Open {
        Open {
            help: self.show_help,
            remove: self.confirm_remove.is_some(),
            folder: self.menus.folder_menu.is_some(),
            filter: self.menus.filter_menu.is_some(),
            recent: self.menus.recent_menu.is_some(),
            layouts: self.menus.layout_open,
            more: self.menus.top_more,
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
            "help {} settings {} remove {} menus layout {} top {}",
            self.show_help,
            self.settings_window.is_some(),
            self.confirm_remove.is_some(),
            self.menus.layout_open,
            self.menus.top_more
        )
    }
}

/// The menus, of which most close the others as they open.
#[derive(Default)]
pub(crate) struct Menus {
    /// The menu of one of the filter buttons.
    filter_menu: Option<Filter>,
    /// The menu of a sidebar folder.
    pub(super) folder_menu: Option<FolderMenu>,
    /// The layouts under the top bar's layout button.
    layout_open: bool,
    /// The narrow top bar's "…".
    top_more: bool,
    /// The menu of a recently opened item, and where it is.
    recent_menu: Option<(PathBuf, Point<Pixels>)>,
    /// Where the press that last closed a menu from outside went down, and the
    /// menu's name.
    ///
    /// A press on the menu's own button closes it that way first, and its click
    /// must not open it again.
    menu_closed_at: Option<(Point<Pixels>, &'static str)>,
}

impl Menus {
    /// Whether a menu that has the keys is open.
    pub(crate) fn any_open(&self) -> bool {
        self.folder_menu.is_some() || self.filter_menu.is_some() || self.recent_menu.is_some() || self.top_more
    }

    pub(crate) fn close_all(&mut self) {
        (self.folder_menu, self.filter_menu, self.recent_menu) = (None, None, None);
        (self.layout_open, self.top_more) = (false, false);
    }

    /// Closes the menus of the library, whose filters and sidebar are not on screen.
    pub(crate) fn close_those_of_library(&mut self) {
        (self.folder_menu, self.filter_menu) = (None, None);
    }

    pub(crate) fn more_open(&self) -> bool {
        self.top_more
    }

    /// Opens or closes the "…" of a narrow top bar with a click on it.
    pub(crate) fn toggle_more(&mut self, ev: &gpui::ClickEvent) {
        let closed = self.click_closed(ev, "top-more");
        self.top_more = !self.top_more && !closed;
    }

    pub(crate) fn close_top_more(&mut self) {
        self.top_more = false;
    }

    pub(crate) fn layouts_open(&self) -> bool {
        self.layout_open
    }

    pub(crate) fn open_layouts(&mut self) {
        self.layout_open = true;
    }

    pub(crate) fn close_layouts(&mut self) {
        self.layout_open = false;
    }

    pub(crate) fn filter_menu(&self) -> Option<Filter> {
        self.filter_menu
    }

    /// Whether `ev`, a click on the button of `filter` called `name`, asks for its menu. It
    /// does not where that was open.
    pub(crate) fn click_opens_filter(&mut self, ev: &gpui::ClickEvent, filter: Filter, name: &'static str) -> bool {
        !self.click_closed(ev, name) && self.filter_menu != Some(filter)
    }

    pub(crate) fn open_filter_menu(&mut self, filter: Filter) {
        self.filter_menu = Some(filter);
    }

    pub(crate) fn close_filter_menu(&mut self) {
        self.filter_menu = None;
    }

    /// Opens the menu of `path` among the recently opened, where it was right-clicked.
    pub(crate) fn open_recent_menu(&mut self, path: PathBuf, at: Point<Pixels>) {
        self.recent_menu = Some((path, at));
    }

    pub(crate) fn recent_menu(&self) -> Option<(&Path, Point<Pixels>)> {
        self.recent_menu.as_ref().map(|(path, at)| (path.as_path(), *at))
    }

    pub(crate) fn close_recent_menu(&mut self) {
        self.recent_menu = None;
    }

    /// Takes note that `ev`, a press outside the menu called `name`, closed it.
    /// The press may be on the menu's own button (see `click_closed`).
    pub(crate) fn menu_closed_by(&mut self, ev: &gpui::MouseDownEvent, name: &'static str) {
        self.menu_closed_at = Some((ev.position, name));
    }

    /// Whether `ev`, a click on the button of the menu called `name`, is the
    /// press that just closed that menu. The click then leaves it closed.
    pub(crate) fn click_closed(&mut self, ev: &gpui::ClickEvent, name: &'static str) -> bool {
        let closed = self.menu_closed_at.take();
        matches!(ev, gpui::ClickEvent::Mouse(m) if Some((m.down.position, name)) == closed)
    }

    #[cfg(test)]
    pub(crate) fn open_more(&mut self) {
        self.top_more = true;
    }
}
