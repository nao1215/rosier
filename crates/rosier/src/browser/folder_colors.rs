//! Reading the colors of the sidebar's folders and changing them.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::Context;

use crate::app::Rosier;
use crate::folder_colors::{self, Change};
use crate::i18n;
use crate::jobs;
use crate::watch::Changed;

/// A folder, and what saves the change to its colors. The color writer runs it.
pub(crate) type ColorSave = (PathBuf, Box<dyn FnOnce() -> anyhow::Result<()> + Send>);

/// The colors being read and saved.
pub(crate) struct Colors {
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
    pub(crate) fn new(writer: async_channel::Sender<ColorSave>) -> Self {
        Self { reading: None, queued: HashSet::new(), writer, saving: 0 }
    }
}

impl crate::app::Base {
    /// The folders the sidebar lists: the library folders and the folders
    /// in them.
    fn sidebar_folders(&self) -> impl Iterator<Item = &PathBuf> {
        self.lib.sources().iter().map(|s| &s.path).chain(self.lib.side_folders().iter().flatten().map(|f| &f.path))
    }
}

impl crate::browser::Browser {
    /// Reads the colors of every folder the sidebar lists.
    fn read_folder_colors(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        let all = base.sidebar_folders().cloned().collect();
        self.read_colors(base, all, cx);
    }

    /// Reads the colors of the folders new to the sidebar, and forgets
    /// those of the folders that left it.
    pub(crate) fn read_new_folder_colors(&mut self, base: &mut crate::app::Base, cx: &mut Context<Rosier>) {
        // Not for the one picture shown before the library is loaded: its
        // folders are not watched yet.
        if !base.ingest.is_loaded() {
            return;
        }
        let listed: HashSet<PathBuf> = base.sidebar_folders().cloned().collect();
        base.lib.keep_colors_of(&listed);
        self.colors.queued.retain(|folder| listed.contains(folder));
        if let Some(being_read) = &mut self.colors.reading {
            being_read.retain(|folder| listed.contains(folder));
        }
        let being_read = |folder: &PathBuf| self.colors.reading.as_ref().is_some_and(|read| read.contains(folder));
        let new =
            listed.into_iter().filter(|folder| !base.lib.knows_colors_of(folder) && !being_read(folder)).collect();
        self.read_colors(base, new, cx);
    }

    /// Reads again the colors of those of `paths` the sidebar lists.
    fn reread_folder_colors(&mut self, base: &mut crate::app::Base, paths: Vec<PathBuf>, cx: &mut Context<Rosier>) {
        let paths: HashSet<PathBuf> = paths.into_iter().collect();
        let changed = base.sidebar_folders().filter(|folder| paths.contains(*folder)).cloned().collect();
        self.read_colors(base, changed, cx);
    }

    /// Reads folder colors again after the watcher saw extended attributes
    /// change, where Finder keeps a folder's tags.
    ///
    /// It reads those of the changed folders, or of every folder when the
    /// watcher cannot say where.
    pub(crate) fn attributes_changed(
        &mut self,
        base: &mut crate::app::Base,
        changed: Changed,
        cx: &mut Context<Rosier>,
    ) {
        match changed {
            Changed::Paths(paths) => self.reread_folder_colors(base, paths, cx),
            Changed::Unknown => self.read_folder_colors(base, cx),
        }
    }

    /// Reads the colors of `folders` in the background. Folders asked for while
    /// a pass runs are read after it, since it may have passed them already.
    fn read_colors(&mut self, base: &mut crate::app::Base, folders: Vec<PathBuf>, cx: &mut Context<Rosier>) {
        if folders.is_empty() {
            return;
        }
        if self.colors.reading.is_some() {
            self.colors.queued.extend(folders);
            return;
        }
        self.colors.reading = Some(folders.iter().cloned().collect());
        let db = base.saver.db_path().clone();
        jobs::steps(cx, async move |this, cx| {
            // A change made while the folders were still being registered
            // would be missed if the pass had already read its folder. The
            // watch is asked for here, as a load starts it after this pass.
            let watch_ready = this.update(cx, |this, _| this.base.ingest.watch_ready());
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
                        this.base.lib.learn_colors(listed);
                    }
                    Err(e) => log::warn!("could not read the folder colors: {e:#}"),
                }
                let queued = this.browser.colors.queued.drain().collect();
                this.browser.read_colors(&mut this.base, queued, cx);
                cx.notify();
            });
        });
    }

    /// Makes `change` to the colors of the folder `dir`, after the changes
    /// asked for before it. When it cannot be saved, the status bar says so and
    /// the folder keeps the colors it had.
    pub(crate) fn change_folder_colors(
        &mut self,
        base: &mut crate::app::Base,
        dir: PathBuf,
        change: Change,
        cx: &mut Context<Rosier>,
    ) {
        let save = folder_colors::change(base.saver.db_path(), &dir, change);
        if self.colors.writer.try_send((dir, Box::new(save))).is_ok() {
            self.colors.saving += 1;
            cx.notify();
        }
    }
}

impl Rosier {
    /// Starts the one writer of folder colors. It runs apart from the view,
    /// so a change given to it is made even when the window closes first,
    /// and quitting waits for it as for the marks (a few seconds at most).
    pub(crate) fn start_color_writer(cx: &mut Context<Self>) -> async_channel::Sender<ColorSave> {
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
        jobs::listen(cx, saved_rx, move |this, (dir, saved), cx| {
            this.colors_saved(dir, saved, cx);
            true
        });
        crate::app::wait_at_quit(tx.clone(), stopped_rx, cx);
        tx
    }

    /// Reads the colors of `dir` back after the writer changed them. The status
    /// bar tells of a save that failed.
    fn colors_saved(&mut self, dir: PathBuf, saved: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.browser.colors.saving = self.browser.colors.saving.saturating_sub(1);
        if let Err(e) = saved {
            log::warn!("could not save the colors of {}: {e:#}", dir.display());
            let name = self.base.names().folder_alias(&dir);
            let name =
                name.unwrap_or_else(|| dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy().into_owned());
            self.save_failed(i18n::tf("status.colors_error", &[("name", name)]), cx);
        }
        self.browser.reread_folder_colors(&mut self.base, vec![dir], cx);
        cx.notify();
    }
}

impl crate::app::Browser {
    /// Whether folder colors are being saved or read, so the sidebar may
    /// not show them yet.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn colors_busy(&self) -> bool {
        self.colors.reading.is_some() || self.colors.saving > 0
    }
}
