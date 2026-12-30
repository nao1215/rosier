//! What is open over the screen, such as menus, dialogs and the lock.

use std::path::PathBuf;

use gpui::{Pixels, Point};

use super::{PaneMenu, folder_colors};

pub(crate) struct Shell {
    /// Whether the shortcut sheet (?) is open.
    pub(crate) show_help: bool,
    /// Where the shortcut sheet is scrolled to (the keys scroll it too).
    pub(crate) help_scroll: gpui::ScrollHandle,
    /// The settings window, while it is open.
    pub(crate) settings_window: Option<crate::ui_settings::SettingsWindow>,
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
    pub(super) menu_closed_at: Option<(Point<Pixels>, &'static str)>,
    /// The scrollbar being dragged, and where on its thumb it was grabbed.
    pub(crate) scroll_drag: Option<(crate::ui_scrollbar::Bar, f32)>,
    /// The lock screen, while it is over everything.
    pub(crate) locked: Option<crate::ui_lock::Locked>,
    /// Counts the pictures picked for the lock screen, so that only the last is kept.
    pub(crate) lock_pick: u32,
    /// What the lock screen asks for, if there is one.
    pub(crate) password: Option<crate::lock::Password>,
    /// A box that had the keys is gone, so they go back to the window.
    pub(crate) keys_back: bool,
}

impl Shell {
    pub(super) fn new() -> Self {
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
