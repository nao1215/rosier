//! What is open over the screen, such as menus, dialogs and the lock.

use std::path::{Path, PathBuf};

use gpui::{Pixels, Point};

use crate::app::{PaneMenu, folder_colors};
use crate::lock::{self, Password};

pub(crate) mod help;
pub(crate) mod lock_screen;
mod remove;
pub(crate) mod settings;

pub(crate) struct Shell {
    /// Whether the shortcut sheet (?) is open.
    pub(crate) show_help: bool,
    /// Where the shortcut sheet is scrolled to (the keys scroll it too).
    pub(crate) help_scroll: gpui::ScrollHandle,
    /// The settings window, while it is open.
    pub(crate) settings_window: Option<crate::shell::settings::SettingsWindow>,
    /// The source folder the remove dialog asks about.
    pub(crate) confirm_remove: Option<i64>,
    /// The menu of the filter buttons that is open.
    pub(crate) filter_menu: Option<crate::ui_filter::Filter>,
    /// The menu of a sidebar folder, while it is open.
    pub(crate) folder_menu: Option<folder_colors::FolderMenu>,
    /// The layout menu under the top bar's layout button is open.
    pub(crate) layout_open: bool,
    /// The pane whose menu is open, and which one.
    pub(crate) pane_menu: Option<(usize, PaneMenu)>,
    /// The narrow top bar's "…" menu is open.
    pub(crate) top_more: bool,
    /// The item of that row whose menu is open, and where.
    pub(crate) recent_menu: Option<(PathBuf, Point<Pixels>)>,
    /// Where the press that last closed a menu from outside went down, and the
    /// menu's name.
    ///
    /// A press on the menu's own button closes it that way first, and its click
    /// must not open it again.
    pub(crate) menu_closed_at: Option<(Point<Pixels>, &'static str)>,
    /// The scrollbar being dragged, and where on its thumb it was grabbed.
    pub(crate) scroll_drag: Option<(crate::ui_scrollbar::Bar, f32)>,
    /// The lock screen, while it is over everything.
    pub(crate) locked: Option<crate::shell::lock_screen::Locked>,
    /// Counts the pictures picked for the lock screen, so that only the last is kept.
    pub(crate) lock_pick: u32,
    /// What the lock screen asks for, if there is one.
    pub(crate) password: Option<crate::lock::Password>,
    /// A box that had the keys is gone, so they go back to the window.
    pub(crate) keys_back: bool,
}

impl Shell {
    /// Asks whether folder `id` is to be taken out of the library.
    pub(crate) fn ask_to_remove(&mut self, id: i64) {
        self.confirm_remove = Some(id);
    }

    pub(crate) fn open_pane_menu(&mut self, ix: usize, menu: PaneMenu) {
        self.pane_menu = Some((ix, menu));
    }

    pub(crate) fn close_help(&mut self) {
        self.show_help = false;
    }

    /// Lets go of the scroll bar held.
    pub(crate) fn let_go_of_bar(&mut self) {
        self.scroll_drag = None;
    }

    /// Has a picture still being read for the lock screen come too late.
    pub(crate) fn pick_lock_picture_anew(&mut self) {
        self.lock_pick += 1;
    }

    pub(crate) fn keep_password(&mut self, password: Option<Password>) {
        self.password = password;
    }

    /// Reads the password again, which another rosier may have changed.
    pub(crate) fn read_password_again(&mut self, db_path: &Path) {
        self.password = lock::read_again(db_path, self.password.take());
    }

    pub(crate) fn close_folder_menu(&mut self) {
        self.folder_menu = None;
    }

    pub(crate) fn close_filter_menu(&mut self) {
        self.filter_menu = None;
    }

    pub(crate) fn close_recent_menu(&mut self) {
        self.recent_menu = None;
    }

    pub(crate) fn close_layouts(&mut self) {
        self.layout_open = false;
    }

    pub(crate) fn close_top_more(&mut self) {
        self.top_more = false;
    }

    /// Gives the keys back to the window at the next frame.
    pub(crate) fn give_keys_back(&mut self) {
        self.keys_back = true;
    }

    pub(crate) fn close_pane_menu(&mut self) {
        self.pane_menu = None;
    }

    pub(crate) fn close_menus(&mut self) {
        (self.folder_menu, self.filter_menu, self.recent_menu, self.pane_menu) = (None, None, None, None);
        (self.layout_open, self.top_more) = (false, false);
    }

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
}
