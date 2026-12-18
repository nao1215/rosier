//! The colors of the sidebar's folders: reading them, and the menu that
//! changes them.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{Context, Pixels, Point};

use super::Rosier;
use crate::folder_colors::{self, Change, Color};
use crate::i18n;
use crate::watch::{self, Changed};

/// The colors menu of a sidebar folder: a row for each color, then
/// "Remove all".
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColorMenu {
    pub dir: PathBuf,
    /// Where a right-click opened it. Opened with a key, it hangs below
    /// the folder's row.
    pub at: Option<Point<Pixels>>,
    /// The row the keys are on.
    pub cursor: Option<usize>,
}

impl ColorMenu {
    pub const REMOVE_ALL: usize = Color::ALL.len();

    /// What picking `row` does to a folder that has `colors`: a color it
    /// has comes off, another goes on.
    fn picked(row: usize, colors: &[Color]) -> Change {
        match Color::ALL.get(row) {
            Some(color) if colors.contains(color) => Change::Take(*color),
            Some(color) => Change::Put(*color),
            None => Change::TakeAll,
        }
    }
}

impl Rosier {
    /// The folders the sidebar lists: the library folders and the folders
    /// in them.
    fn sidebar_folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.lib.sources.iter().map(|s| &s.path).chain(self.lib.side_folders.iter().flatten().map(|f| &f.path))
    }

    /// Reads the colors of every folder the sidebar lists.
    pub(crate) fn read_folder_colors(&mut self, cx: &mut Context<Self>) {
        let all = self.sidebar_folders().cloned().collect();
        self.read_colors(all, cx);
    }

    /// Reads the colors of the folders new to the sidebar, and forgets
    /// those of the folders that left it.
    pub(crate) fn read_new_folder_colors(&mut self, cx: &mut Context<Self>) {
        // Not for the one picture shown before the library is loaded: its
        // folders are not watched yet.
        if !self.loaded {
            return;
        }
        let listed: HashSet<PathBuf> = self.sidebar_folders().cloned().collect();
        self.lib.folder_colors.retain(|folder, _| listed.contains(folder));
        self.colors_queued.retain(|folder| listed.contains(folder));
        if let Some(being_read) = &mut self.reading_colors {
            being_read.retain(|folder| listed.contains(folder));
        }
        let being_read = |folder: &PathBuf| self.reading_colors.as_ref().is_some_and(|read| read.contains(folder));
        let new = listed
            .into_iter()
            .filter(|folder| !self.lib.folder_colors.contains_key(folder) && !being_read(folder))
            .collect();
        self.read_colors(new, cx);
    }

    /// Reads again the colors of those of `paths` the sidebar lists.
    pub(crate) fn reread_folder_colors(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let paths: HashSet<PathBuf> = paths.into_iter().collect();
        let changed = self.sidebar_folders().filter(|folder| paths.contains(*folder)).cloned().collect();
        self.read_colors(changed, cx);
    }

    /// The watcher saw extended attributes change, where Finder keeps a
    /// folder's tags: the colors of those folders are read again, or of
    /// every folder when it cannot say where.
    pub(crate) fn attributes_changed(&mut self, changed: Changed, cx: &mut Context<Self>) {
        match changed {
            Changed::Paths(paths) => self.reread_folder_colors(paths, cx),
            Changed::Unknown => self.read_folder_colors(cx),
        }
    }

    /// Reads the colors of `folders` in the background. Folders asked for
    /// while a pass runs are read after it, which may have passed them
    /// already.
    fn read_colors(&mut self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        if folders.is_empty() {
            return;
        }
        if self.reading_colors.is_some() {
            self.colors_queued.extend(folders);
            return;
        }
        self.reading_colors = Some(folders.iter().cloned().collect());
        let db = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            // A change made while the folders were still being registered
            // would be missed if the pass had already read its folder. The
            // watch is asked for here, as a load starts it after this pass.
            let watch_ready = this.update(cx, |this, _| this.watch.as_ref().map(watch::Watch::ready));
            if let Ok(Some(ready)) = watch_ready {
                let _ = ready.recv().await;
            }
            let read = cx.background_executor().spawn(async move { folder_colors::read(&db, &folders) }).await;
            let _ = this.update(cx, |this, cx| {
                // Without the folders that left the sidebar meanwhile.
                let still_listed = this.reading_colors.take().unwrap_or_default();
                match read {
                    Ok(colors) => {
                        let listed = colors.into_iter().filter(|(folder, _)| still_listed.contains(folder));
                        this.lib.folder_colors.extend(listed);
                    }
                    Err(e) => log::warn!("could not read the folder colors: {e:#}"),
                }
                let queued = this.colors_queued.drain().collect();
                this.read_colors(queued, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes `change` to the colors of the folder `dir`, after the changes
    /// asked for before it, and says so when it could not be saved: the
    /// folder then keeps the colors it had.
    pub(crate) fn change_folder_colors(&mut self, dir: PathBuf, change: Change, cx: &mut Context<Self>) {
        let save = folder_colors::change(&self.db_path, &dir, change);
        let earlier = self.saving_colors.take();
        self.saving_colors = Some(cx.spawn(async move |this, cx| {
            if let Some(earlier) = earlier {
                earlier.await;
            }
            let saved = cx.background_executor().spawn(async move { save() }).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = saved {
                    log::warn!("could not save the colors of {}: {e:#}", dir.display());
                    let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy().into_owned();
                    this.save_failed(i18n::tf("status.colors_error", &[("name", name)]), cx);
                }
                this.reread_folder_colors(vec![dir], cx);
            });
        }));
    }

    /// Opens the colors menu of the folder `dir`: at `at`, where a
    /// right-click asked for it, or for the keys, which start on its first
    /// row.
    pub(crate) fn open_color_menu(&mut self, dir: PathBuf, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        self.close_menus();
        self.color_menu = Some(ColorMenu { dir, at, cursor: at.is_none().then_some(0) });
        cx.notify();
    }

    /// A key while the colors menu is open: Up and Down move through its
    /// rows, Enter picks the one they are on.
    pub(crate) fn color_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.color_menu else { return };
        match (key, menu.cursor) {
            ("down", at) => menu.cursor = Some(at.map_or(0, |row| (row + 1).min(ColorMenu::REMOVE_ALL))),
            ("up", at) => menu.cursor = Some(at.map_or(ColorMenu::REMOVE_ALL, |row| row.saturating_sub(1))),
            ("enter", Some(row)) => self.pick_color_menu_row(row, cx),
            _ => return,
        }
        cx.notify();
    }

    /// Closes the colors menu and does to its folder what `row` says.
    pub(crate) fn pick_color_menu_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.color_menu.take() else { return };
        let change = ColorMenu::picked(row, self.lib.colors_of(&menu.dir));
        self.change_folder_colors(menu.dir, change, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_row_puts_its_color_on_or_takes_it_off() {
        let has = [Color::Orange, Color::Gray];
        assert_eq!(Color::ALL[..2], [Color::Red, Color::Orange]);
        assert_eq!(ColorMenu::picked(0, &has), Change::Put(Color::Red));
        assert_eq!(ColorMenu::picked(1, &has), Change::Take(Color::Orange));
        assert_eq!(ColorMenu::picked(ColorMenu::REMOVE_ALL, &has), Change::TakeAll);
    }
}
