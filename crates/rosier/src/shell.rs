//! What is open over the screen, such as menus, dialogs and the lock.
//!
//! Nothing outside sees the fields. Others ask what is open and have it opened or closed.

use std::path::{Path, PathBuf};

use gpui::{Bounds, Pixels, Point};

use crate::lock::{self, Password};
use crate::ui_filter::Filter;
use crate::ui_scrollbar::Bar;

mod folder_menu;
pub(crate) mod help;
pub(crate) mod lock_screen;
mod menus;
#[cfg(test)]
mod probe;
mod remove;
pub(crate) mod settings;

pub(crate) use folder_menu::FolderMenu;
pub(crate) use menus::{Open, Over, PaneMenu};

pub(crate) struct Shell {
    /// Whether the shortcut sheet (?) is open.
    show_help: bool,
    /// Where the shortcut sheet is scrolled to (the keys scroll it too).
    help_scroll: gpui::ScrollHandle,
    /// The settings window, while it is open.
    settings_window: Option<settings::SettingsWindow>,
    /// The source folder the remove dialog asks about.
    confirm_remove: Option<i64>,
    /// The menu of the filter buttons that is open.
    filter_menu: Option<Filter>,
    /// The menu of a sidebar folder, while it is open.
    folder_menu: Option<FolderMenu>,
    /// The layout menu under the top bar's layout button is open.
    layout_open: bool,
    /// The pane whose menu is open, and which one.
    pane_menu: Option<(usize, PaneMenu)>,
    /// The narrow top bar's "…" menu is open.
    top_more: bool,
    /// The item of that row whose menu is open, and where.
    recent_menu: Option<(PathBuf, Point<Pixels>)>,
    /// Where the press that last closed a menu from outside went down, and the
    /// menu's name.
    ///
    /// A press on the menu's own button closes it that way first, and its click
    /// must not open it again.
    menu_closed_at: Option<(Point<Pixels>, &'static str)>,
    /// The scrollbar being dragged, and where on its thumb it was grabbed.
    scroll_drag: Option<(Bar, f32)>,
    /// The lock screen, while it is over everything.
    locked: Option<lock_screen::Locked>,
    /// Counts the pictures picked for the lock screen, so that only the last is kept.
    lock_pick: u32,
    /// What the lock screen asks for, if there is one.
    password: Option<Password>,
    /// A box that had the keys is gone, so they go back to the window.
    keys_back: bool,
}

impl Shell {
    pub(crate) fn new() -> Self {
        Self {
            show_help: false,
            help_scroll: gpui::ScrollHandle::new(),
            settings_window: None,
            confirm_remove: None,
            filter_menu: None,
            folder_menu: None,
            layout_open: false,
            pane_menu: None,
            top_more: false,
            recent_menu: None,
            menu_closed_at: None,
            scroll_drag: None,
            locked: None,
            lock_pick: 0,
            password: None,
            keys_back: false,
        }
    }

    /// Asks whether folder `id` is to be taken out of the library.
    pub(crate) fn ask_to_remove(&mut self, id: i64) {
        self.confirm_remove = Some(id);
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

    /// Takes hold of the scroll bar `bar`, `grab` below the top of its thumb.
    pub(crate) fn hold_bar(&mut self, bar: Bar, grab: f32) {
        self.scroll_drag = Some((bar, grab));
    }

    /// How far below the top of its thumb `bar` is held, if it is.
    pub(crate) fn held_bar(&self, bar: Bar) -> Option<f32> {
        self.scroll_drag.filter(|(held, _)| *held == bar).map(|(_, grab)| grab)
    }

    /// Lets go of the scroll bar held. Returns whether one was.
    pub(crate) fn let_go_of_bar(&mut self) -> bool {
        self.scroll_drag.take().is_some()
    }

    /// Has a picture still being read for the lock screen come too late.
    pub(crate) fn pick_lock_picture_anew(&mut self) {
        self.lock_pick += 1;
    }

    pub(crate) fn keep_password(&mut self, password: Option<Password>) {
        self.password = password;
    }

    pub(crate) fn has_password(&self) -> bool {
        self.password.is_some()
    }

    /// Reads the password again, which another rosier may have changed.
    fn read_password_again(&mut self, db_path: &Path) {
        self.password = lock::read_again(db_path, self.password.take());
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.locked.is_some()
    }

    /// Notes that the board was open as the window was locked, for it to open again with the
    /// window. Returns false when it is not locked.
    pub(crate) fn board_comes_back(&mut self) -> bool {
        self.locked.as_mut().map(|locked| locked.board = true).is_some()
    }

    /// Whether the board waits for the end of the lock.
    pub(crate) fn board_is_behind_lock(&self) -> bool {
        self.locked.as_ref().is_some_and(|locked| locked.board)
    }

    /// Notes that picture in picture was open as the window was locked, `at` its place if that is
    /// known. Returns false when it is not locked.
    pub(crate) fn pip_comes_back(&mut self, at: Option<Bounds<Pixels>>) -> bool {
        self.locked.as_mut().map(|locked| locked.pip = Some(at)).is_some()
    }

    /// Gives the keys back to the window at the next frame.
    pub(crate) fn give_keys_back(&mut self) {
        self.keys_back = true;
    }

    /// Whether the window gets the keys back now.
    pub(crate) fn take_keys_back(&mut self) -> bool {
        std::mem::take(&mut self.keys_back)
    }
}
