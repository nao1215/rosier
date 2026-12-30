//! Reading the colors of the sidebar's folders, and the menu of a sidebar
//! folder, which opens it in the file manager and changes its colors.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{Context, Pixels, Point};

use super::Rosier;
use crate::folder_colors::{self, Change, Color};
use crate::i18n;
use crate::watch::{self, Changed};

/// A folder, and what saves the change to its colors. The color writer runs it.
pub(crate) type ColorSave = (PathBuf, Box<dyn FnOnce() -> anyhow::Result<()> + Send>);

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

/// The colors being read and saved.
pub(super) struct Colors {
    /// The folders whose colors are being read in the background.
    reading: Option<HashSet<PathBuf>>,
    /// The folders to read after those.
    queued: HashSet<PathBuf>,
    /// The one writer of folder colors, which makes them in the order asked
    /// and finishes them when the window closes first.
    writer: async_channel::Sender<ColorSave>,
    /// How many changes were given to the writer whose folders are not read back yet.
    saving: usize,
}

impl Colors {
    pub(super) fn new(writer: async_channel::Sender<ColorSave>) -> Self {
        Self { reading: None, queued: HashSet::new(), writer, saving: 0 }
    }
}

impl Rosier {
    /// The folders the sidebar lists: the library folders and the folders
    /// in them.
    fn sidebar_folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.lib.sources.iter().map(|s| &s.path).chain(self.lib.side_folders.iter().flatten().map(|f| &f.path))
    }

    /// Whether folder colors are being saved or read, so the sidebar may
    /// not show them yet.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn colors_busy(&self) -> bool {
        self.browser.colors.reading.is_some() || self.browser.colors.saving > 0
    }

    /// Reads the colors of every folder the sidebar lists.
    fn read_folder_colors(&mut self, cx: &mut Context<Self>) {
        let all = self.sidebar_folders().cloned().collect();
        self.read_colors(all, cx);
    }

    /// Reads the colors of the folders new to the sidebar, and forgets
    /// those of the folders that left it.
    pub(super) fn read_new_folder_colors(&mut self, cx: &mut Context<Self>) {
        // Not for the one picture shown before the library is loaded: its
        // folders are not watched yet.
        if !self.ingest.loaded {
            return;
        }
        let listed: HashSet<PathBuf> = self.sidebar_folders().cloned().collect();
        self.lib.folder_colors.retain(|folder, _| listed.contains(folder));
        self.browser.colors.queued.retain(|folder| listed.contains(folder));
        if let Some(being_read) = &mut self.browser.colors.reading {
            being_read.retain(|folder| listed.contains(folder));
        }
        let being_read =
            |folder: &PathBuf| self.browser.colors.reading.as_ref().is_some_and(|read| read.contains(folder));
        let new = listed
            .into_iter()
            .filter(|folder| !self.lib.folder_colors.contains_key(folder) && !being_read(folder))
            .collect();
        self.read_colors(new, cx);
    }

    /// Reads again the colors of those of `paths` the sidebar lists.
    fn reread_folder_colors(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let paths: HashSet<PathBuf> = paths.into_iter().collect();
        let changed = self.sidebar_folders().filter(|folder| paths.contains(*folder)).cloned().collect();
        self.read_colors(changed, cx);
    }

    /// Reads folder colors again after the watcher saw extended attributes
    /// change, where Finder keeps a folder's tags.
    ///
    /// It reads those of the changed folders, or of every folder when the
    /// watcher cannot say where.
    pub(super) fn attributes_changed(&mut self, changed: Changed, cx: &mut Context<Self>) {
        match changed {
            Changed::Paths(paths) => self.reread_folder_colors(paths, cx),
            Changed::Unknown => self.read_folder_colors(cx),
        }
    }

    /// Reads the colors of `folders` in the background. Folders asked for while
    /// a pass runs are read after it, since it may have passed them already.
    fn read_colors(&mut self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        if folders.is_empty() {
            return;
        }
        if self.browser.colors.reading.is_some() {
            self.browser.colors.queued.extend(folders);
            return;
        }
        self.browser.colors.reading = Some(folders.iter().cloned().collect());
        let db = self.saver.db_path.clone();
        cx.spawn(async move |this, cx| {
            // A change made while the folders were still being registered
            // would be missed if the pass had already read its folder. The
            // watch is asked for here, as a load starts it after this pass.
            let watch_ready = this.update(cx, |this, _| this.ingest.watch.as_ref().map(watch::Watch::ready));
            if let Ok(Some(ready)) = watch_ready {
                let _ = ready.recv().await;
            }
            let read = cx.background_executor().spawn(async move { folder_colors::read(&db, &folders) }).await;
            let _ = this.update(cx, |this, cx| {
                // Without the folders that left the sidebar meanwhile.
                let still_listed = this.browser.colors.reading.take().unwrap_or_default();
                match read {
                    Ok(colors) => {
                        let listed = colors.into_iter().filter(|(folder, _)| still_listed.contains(folder));
                        this.lib.folder_colors.extend(listed);
                    }
                    Err(e) => log::warn!("could not read the folder colors: {e:#}"),
                }
                let queued = this.browser.colors.queued.drain().collect();
                this.read_colors(queued, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts the one writer of folder colors. It runs apart from the view,
    /// so a change given to it is made even when the window closes first,
    /// and quitting waits for it as for the marks (a few seconds at most).
    pub(super) fn start_color_writer(cx: &mut Context<Self>) -> async_channel::Sender<ColorSave> {
        let (tx, rx) = async_channel::unbounded::<ColorSave>();
        let (saved_tx, saved_rx) = async_channel::unbounded::<(PathBuf, anyhow::Result<()>)>();
        let (stopped_tx, stopped_rx) = std::sync::mpsc::channel::<()>();
        cx.background_executor()
            .spawn(async move {
                let _stopped = stopped_tx;
                while let Ok((dir, save)) = rx.recv().await {
                    let _ = saved_tx.send((dir, save())).await;
                }
            })
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok((dir, saved)) = saved_rx.recv().await {
                if this.update(cx, |this, cx| this.colors_saved(dir, saved, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        super::wait_at_quit(tx.clone(), stopped_rx, cx);
        tx
    }

    /// Makes `change` to the colors of the folder `dir`, after the changes
    /// asked for before it. When it cannot be saved, the status bar says so and
    /// the folder keeps the colors it had.
    pub(crate) fn change_folder_colors(&mut self, dir: PathBuf, change: Change, cx: &mut Context<Self>) {
        let save = folder_colors::change(&self.saver.db_path, &dir, change);
        if self.browser.colors.writer.try_send((dir, Box::new(save))).is_ok() {
            self.browser.colors.saving += 1;
            cx.notify();
        }
    }

    /// Reads the colors of `dir` back after the writer changed them. The status
    /// bar tells of a save that failed.
    fn colors_saved(&mut self, dir: PathBuf, saved: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.browser.colors.saving = self.browser.colors.saving.saturating_sub(1);
        if let Err(e) = saved {
            log::warn!("could not save the colors of {}: {e:#}", dir.display());
            let name = self.folder_alias(&dir);
            let name =
                name.unwrap_or_else(|| dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy().into_owned());
            self.save_failed(i18n::tf("status.colors_error", &[("name", name)]), cx);
        }
        self.reread_folder_colors(vec![dir], cx);
        cx.notify();
    }

    /// Opens the menu of the folder `dir` where a right-click asked for it.
    pub(crate) fn open_folder_menu(&mut self, dir: PathBuf, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.close_menus();
        self.shell.folder_menu = Some(FolderMenu { dir, at: Some(at), top: true, colors: false, cursor: None });
        cx.notify();
    }

    /// Opens the colors of the folder `dir` alone, for the keys, which
    /// start on the first color.
    pub(crate) fn open_color_menu(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.close_menus();
        self.shell.folder_menu = Some(FolderMenu { dir, at: None, top: false, colors: true, cursor: Some(0) });
        cx.notify();
    }

    /// Shows the colors beside "Color ▸" when the pointer went onto it (`on`),
    /// and closes them when it went onto "Open in".
    pub(crate) fn hover_folder_menu_color(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.shell.folder_menu else { return };
        if menu.top && menu.colors != on {
            menu.colors = on;
            menu.cursor = None;
            cx.notify();
        }
    }

    /// Handles a key while the folder menu is open.
    ///
    /// Up and Down move through the rows shown last, and Enter picks the one
    /// they are on. Right goes into the colors and Left back out of them.
    pub(crate) fn folder_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.shell.folder_menu else { return };
        let last = if menu.colors { FolderMenu::REMOVE_ALL } else { FolderMenu::COLOR };
        match (key, menu.cursor) {
            ("down", at) => menu.cursor = Some(at.map_or(0, |row| (row + 1).min(last))),
            ("up", at) => menu.cursor = Some(at.map_or(last, |row| row.saturating_sub(1))),
            ("right" | "enter", Some(FolderMenu::COLOR)) if !menu.colors => {
                menu.colors = true;
                menu.cursor = Some(0);
            }
            ("left", _) if menu.colors && menu.top => {
                menu.colors = false;
                menu.cursor = Some(FolderMenu::COLOR);
            }
            ("enter", Some(FolderMenu::OPEN)) if !menu.colors => self.open_folder_in_file_manager(cx),
            ("enter", Some(row)) => self.pick_color_menu_row(row, cx),
            _ => return,
        }
        cx.notify();
    }

    /// Closes the folder menu and does to its folder what the color row
    /// `row` says.
    pub(crate) fn pick_color_menu_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.shell.folder_menu.take() else { return };
        let change = FolderMenu::picked(row);
        self.change_folder_colors(menu.dir, change, cx);
        cx.notify();
    }

    /// Closes the folder menu and opens its folder in the system's file
    /// manager, which is Finder, File Explorer or whatever xdg-open picks.
    pub(crate) fn open_folder_in_file_manager(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.shell.folder_menu.take() else { return };
        cx.open_with_system(&menu.dir);
        cx.notify();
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
