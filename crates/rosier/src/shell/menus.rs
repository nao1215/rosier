//! The menus, with which are open and what closes them.

use std::path::{Path, PathBuf};

use gpui::{Pixels, Point};

use super::{FolderMenu, Shell, settings};

/// A menu that belongs to one pane. Only one is open at a time, and a press
/// outside it closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneMenu {
    /// How the picture fills the pane.
    Fit,
    /// Book view and bookmarks.
    Book,
    /// A book's table of contents.
    Contents,
    /// A page of the filmstrip.
    Page,
    /// A video's speed.
    Speed,
    /// A video's audio and subtitles.
    Tracks,
    /// The "…" of a narrow player bar.
    More,
}

impl PaneMenu {
    pub(crate) fn id(self) -> &'static str {
        match self {
            PaneMenu::Fit => "fit-menu",
            PaneMenu::Book => "book-menu",
            PaneMenu::Contents => "contents-menu",
            PaneMenu::Page => "page-menu",
            PaneMenu::Speed => "speed-menu",
            PaneMenu::Tracks => "track-menu",
            PaneMenu::More => "more-menu",
        }
    }

    /// Whether it hangs from the top bar, not over the player bar.
    pub(crate) fn below_top_bar(self) -> bool {
        matches!(self, PaneMenu::Fit | PaneMenu::Book)
    }
}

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
    pane: bool,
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
            pane: self.menus.pane_menu.is_some(),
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
            "help {} settings {} remove {} menus layout {} pane {:?} top {}",
            self.show_help,
            self.settings_window.is_some(),
            self.confirm_remove.is_some(),
            self.menus.layout_open,
            self.menus.pane_menu,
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
    /// The menu of a pane, with the number of the pane.
    pane_menu: Option<(usize, PaneMenu)>,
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
    /// Whether a menu that has the keys is open. `drawn` tells whether the pane it is of shows
    /// that menu now.
    pub(crate) fn any_open(&self, drawn: impl Fn(usize, PaneMenu) -> bool) -> bool {
        self.folder_menu.is_some()
            || self.filter_menu.is_some()
            || self.recent_menu.is_some()
            || self.top_more
            || self.pane_menu.is_some_and(|(ix, menu)| drawn(ix, menu))
    }

    pub(crate) fn close_all(&mut self) {
        (self.folder_menu, self.filter_menu, self.recent_menu, self.pane_menu) = (None, None, None, None);
        (self.layout_open, self.top_more) = (false, false);
    }

    /// Closes the menus of the library, whose filters and sidebar are not on screen.
    pub(crate) fn close_those_of_library(&mut self) {
        (self.folder_menu, self.filter_menu) = (None, None);
    }

    pub(crate) fn open_pane_menu(&mut self, ix: usize, menu: PaneMenu) {
        self.pane_menu = Some((ix, menu));
    }

    pub(crate) fn close_pane_menu(&mut self) {
        self.pane_menu = None;
    }

    /// Closes the menu of a pane if `goes` says so of it.
    pub(crate) fn close_pane_menu_if(&mut self, goes: impl Fn(usize, PaneMenu) -> bool) {
        self.pane_menu.take_if(|(ix, menu)| goes(*ix, *menu));
    }

    /// Opens `menu` for pane `ix` from its button, or closes it, also when this very press
    /// already closed it.
    pub(crate) fn toggle_pane_menu(&mut self, ev: &gpui::ClickEvent, ix: usize, menu: PaneMenu) {
        let closed = self.click_closed(ev, menu.id());
        self.top_more = false;
        self.pane_menu = if self.menu_of(ix, menu) || closed { None } else { Some((ix, menu)) };
    }

    /// The menu of a pane that is open, with the number of the pane.
    pub(crate) fn pane_menu(&self) -> Option<(usize, PaneMenu)> {
        self.pane_menu
    }

    /// Whether `menu` is open for pane `ix`.
    pub(crate) fn menu_of(&self, ix: usize, menu: PaneMenu) -> bool {
        self.pane_menu == Some((ix, menu))
    }

    /// Whether a menu of pane `ix` is open.
    pub(crate) fn pane_has_menu(&self, ix: usize) -> bool {
        self.pane_menu.is_some_and(|(at, _)| at == ix)
    }

    /// Whether a menu of the top bar is open, but for the layouts.
    pub(crate) fn top_menu_open(&self) -> bool {
        self.top_more || self.pane_menu.is_some_and(|(_, menu)| menu.below_top_bar())
    }

    pub(crate) fn fit_menu_open(&self) -> bool {
        self.pane_menu.is_some_and(|(_, menu)| menu == PaneMenu::Fit)
    }

    pub(crate) fn more_open(&self) -> bool {
        self.top_more
    }

    /// Opens or closes the "…" of a narrow top bar with a click on it.
    pub(crate) fn toggle_more(&mut self, ev: &gpui::ClickEvent) {
        let closed = self.click_closed(ev, "top-more");
        self.close_pane_menu_if(|_, menu| menu.below_top_bar());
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
