//! The menu of a sidebar folder, which opens it in the file manager and changes its colors.

use std::path::PathBuf;

use gpui::{Context, Pixels, Point};

use crate::app::Rosier;
use crate::folder_colors::{Change, Color};

/// The menu of a sidebar folder.
///
/// A right-click opens it with two rows, "Open in" the file manager and "Color
/// ▸". The second shows the colors beside it, a row for each color and then
/// "Remove all". C opens the colors alone.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FolderMenu {
    pub dir: PathBuf,
    /// Where a right-click opened it. None when a key did, and then it hangs
    /// below the folder's row.
    pub at: Option<Point<Pixels>>,
    /// Whether the two rows show. C opens the colors without them.
    pub top: bool,
    /// Whether the colors show.
    pub colors: bool,
    /// The row the keys are on, among the colors while they show and among
    /// the two rows otherwise.
    pub cursor: Option<usize>,
    /// Whether it has "Color ▸", which the settings may have turned off.
    pub with_colors: bool,
}

impl FolderMenu {
    pub const REMOVE_ALL: usize = Color::ALL.len();
    /// The rows of the menu a right-click opens, this one and `COLOR`.
    pub const OPEN: usize = 0;
    pub const COLOR: usize = 1;

    /// What picking `row` of the colors does. It puts that color on the folder,
    /// or takes it off if the folder has it by then.
    fn picked(row: usize) -> Change {
        Color::ALL.get(row).map_or(Change::TakeAll, |color| Change::Toggle(*color))
    }
}

/// A color row picked in the folder menu: what to do to the colors of which folder. The menu
/// only says so; the library's colors are changed by the app (`ColorPick::apply`).
#[must_use]
pub(crate) struct ColorPick {
    dir: PathBuf,
    change: Change,
}

impl ColorPick {
    /// Changes the folder's colors as picked, while folder colors are on.
    pub(crate) fn apply(self, app: &mut Rosier, cx: &mut Context<Rosier>) {
        if let Some(on) = app.settings.features().folder_colors() {
            app.browser.colors.change(on, &app.home, self.dir, self.change, cx);
        }
        cx.notify();
    }
}

impl super::Menus {
    /// The menu of a sidebar folder, while it is open.
    pub(crate) fn folder_menu(&self) -> Option<&FolderMenu> {
        self.folder_menu.as_ref()
    }

    pub(crate) fn close_folder_menu(&mut self) {
        self.folder_menu = None;
    }
    /// Shows the colors beside "Color ▸" when the pointer went onto it (`on`),
    /// and closes them when it went onto "Open in".
    pub(crate) fn hover_folder_menu_color(&mut self, on: bool, cx: &mut Context<Rosier>) {
        let Some(menu) = &mut self.folder_menu else { return };
        if menu.top && menu.with_colors && menu.colors != on {
            menu.colors = on;
            menu.cursor = None;
            cx.notify();
        }
    }

    /// Closes the folder menu and opens its folder in the system's file
    /// manager, which is Finder, File Explorer or whatever xdg-open picks.
    pub(crate) fn open_folder_in_file_manager(&mut self, cx: &mut Context<Rosier>) {
        let Some(menu) = self.folder_menu.take() else { return };
        cx.open_with_system(&menu.dir);
        cx.notify();
    }
}

impl crate::app::Overlays<'_> {
    /// Opens the menu of the folder `dir` where a right-click asked for it.
    pub(crate) fn open_folder_menu(&mut self, dir: PathBuf, at: Point<Pixels>, cx: &mut Context<Rosier>) {
        self.close_menus();
        let with_colors = self.settings.features().folder_colors().is_some();
        let menu = FolderMenu { dir, at: Some(at), top: true, colors: false, cursor: None, with_colors };
        self.shell.menus.folder_menu = Some(menu);
        cx.notify();
    }

    /// Opens the colors of the folder `dir` alone, for the keys, which
    /// start on the first color.
    pub(crate) fn open_color_menu(&mut self, dir: PathBuf, cx: &mut Context<Rosier>) {
        if self.settings.features().folder_colors().is_none() {
            return;
        }
        self.close_menus();
        let menu = FolderMenu { dir, at: None, top: false, colors: true, cursor: Some(0), with_colors: true };
        self.shell.menus.folder_menu = Some(menu);
        cx.notify();
    }

    /// Handles a key while the folder menu is open.
    ///
    /// Up and Down move through the rows shown last, and Enter picks the one
    /// they are on. Right goes into the colors and Left back out of them.
    pub(crate) fn folder_menu_key(&mut self, key: &str, cx: &mut Context<Rosier>) -> Option<ColorPick> {
        let menu = self.shell.menus.folder_menu.as_mut()?;
        let last = match (menu.colors, menu.with_colors) {
            (true, _) => FolderMenu::REMOVE_ALL,
            (false, true) => FolderMenu::COLOR,
            (false, false) => FolderMenu::OPEN,
        };
        match (key, menu.cursor) {
            ("down", at) => menu.cursor = Some(at.map_or(0, |row| (row + 1).min(last))),
            ("up", at) => menu.cursor = Some(at.map_or(last, |row| row.saturating_sub(1))),
            ("right" | "enter", Some(FolderMenu::COLOR)) if !menu.colors && menu.with_colors => {
                menu.colors = true;
                menu.cursor = Some(0);
            }
            ("left", _) if menu.colors && menu.top => {
                menu.colors = false;
                menu.cursor = Some(FolderMenu::COLOR);
            }
            ("enter", Some(FolderMenu::OPEN)) if !menu.colors => self.shell.menus.open_folder_in_file_manager(cx),
            ("enter", Some(row)) => return self.pick_color_menu_row(row),
            _ => return None,
        }
        cx.notify();
        None
    }

    /// Closes the folder menu, with what the color row `row` says to do to its folder.
    pub(crate) fn pick_color_menu_row(&mut self, row: usize) -> Option<ColorPick> {
        let menu = self.shell.menus.folder_menu.take()?;
        Some(ColorPick { dir: menu.dir, change: FolderMenu::picked(row) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_row_toggles_its_color() {
        assert_eq!(Color::ALL[..2], [Color::Red, Color::Orange]);
        assert_eq!(FolderMenu::picked(0), Change::Toggle(Color::Red));
        assert_eq!(FolderMenu::picked(1), Change::Toggle(Color::Orange));
        assert_eq!(FolderMenu::picked(FolderMenu::REMOVE_ALL), Change::TakeAll);
    }
}
