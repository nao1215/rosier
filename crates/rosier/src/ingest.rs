//! What is still being read, and the files that wait for the library.

use std::path::{Path, PathBuf};

use crate::db::Source;
use crate::library::Library;
use crate::session::Session;
use crate::watch;

mod given;
mod library;
mod private;
mod readers;
mod rescan;
mod sources;

pub(crate) use given::Dropped;
use given::Opening;
pub(crate) use private::PrivateFiles;

pub(crate) struct Ingest {
    /// True once the index has been read the first time.
    loaded: bool,
    /// True while the database is read or sources are rescanned.
    indexing: bool,
    /// Watches the sources for changes on disk.
    watch: Option<watch::Watch>,
    /// Folders picked during onboarding, not yet added.
    pending_sources: Vec<PathBuf>,
    sync_note: Option<String>,
    index: rescan::IndexReads,
    /// The folders of files opened from outside the library, with their files
    /// (without subfolders), to step through while rosier runs.
    ///
    /// They are not the library's, and rosier does not list, watch or save them
    /// (`library::with_visit`).
    looked: crate::library::Looked,
    /// The files given from outside that wait for the library to have them, one for
    /// each pane they are to open in.
    opening: Vec<Opening>,
    private_files: private::PrivateFiles,
    /// What is read from the files in the background.
    reading: readers::Readers,
    /// The last session, waiting for the library to put the panes back.
    restore: Option<Session>,
    /// The last session's files are all gone. This is checked in the background
    /// at start, as stat can block on a drive that is unplugged or asleep.
    session_files_gone: bool,
}

impl Ingest {
    /// Whether the library was read the first time.
    pub(crate) fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Watches the sources, for the tests.
    #[cfg(test)]
    pub(crate) fn watch(&self) -> Option<&watch::Watch> {
        self.watch.as_ref()
    }

    /// Whether another look at the folders is to follow the one under way.
    #[cfg(test)]
    pub(crate) fn rescans_again(&self) -> bool {
        self.index.again
    }

    #[cfg(test)]
    pub(crate) fn last_session(&self) -> Option<&Session> {
        self.restore.as_ref()
    }

    /// Whether the database or the folders are being read.
    pub(crate) fn is_reading(&self) -> bool {
        self.indexing
    }

    /// The database or the folders are being read from now on.
    pub(crate) fn begin_read(&mut self) {
        self.indexing = true;
    }

    pub(crate) fn end_read(&mut self) {
        self.indexing = false;
    }

    /// Looks no longer at files that the library holds itself, which has `sources`.
    pub(crate) fn leave_held_to_library(&mut self, sources: &[Source], hidden: &[PathBuf]) {
        self.looked = self.looked.without_held(sources, hidden);
    }

    /// Takes the files that the library has now. The others wait on.
    fn take_ready(&mut self, lib: &Library) -> Vec<Opening> {
        let (ready, waiting) = std::mem::take(&mut self.opening).into_iter().partition(|o| o.found(lib).is_some());
        self.opening = waiting;
        ready
    }

    /// Whether the panes of the last session wait for the library.
    pub(crate) fn holds_last_session(&self) -> bool {
        self.restore.is_some()
    }

    pub(crate) fn take_last_session(&mut self) -> Option<Session> {
        self.restore.take()
    }

    pub(crate) fn forget_last_session(&mut self) {
        self.restore = None;
    }

    /// Whether the files the last session showed are all gone.
    pub(crate) fn session_files_gone(&self) -> bool {
        self.session_files_gone
    }

    pub(crate) fn miss_session_files(&mut self) {
        self.session_files_gone = true;
    }

    /// Whether the folder `dir` is only looked at.
    pub(crate) fn looks_at(&self, dir: &Path) -> bool {
        self.looked.has(dir)
    }

    pub(crate) fn private_files(&self) -> &PrivateFiles {
        &self.private_files
    }

    /// The folders picked on the first screen, not added yet.
    pub(crate) fn picked_folders(&self) -> &[PathBuf] {
        &self.pending_sources
    }

    /// Takes the `k`th of them back.
    pub(crate) fn unpick_folder(&mut self, k: usize) {
        if k < self.pending_sources.len() {
            self.pending_sources.remove(k);
        }
    }

    /// Resolves once the folders are watched, if they are.
    pub(crate) fn watch_ready(&self) -> Option<async_channel::Receiver<()>> {
        self.watch.as_ref().map(watch::Watch::ready)
    }

    /// A look, to be made off this thread, at whether a source that is not watched is there now.
    pub(crate) fn missed_source(&self) -> Option<impl FnOnce() -> bool + Send + 'static> {
        self.watch.as_ref().and_then(watch::Watch::missed_one_is_back)
    }

    pub(crate) fn watches(&self) -> bool {
        self.watch.is_some()
    }

    /// What the status bar says until it is closed, or for a while.
    pub(crate) fn note(&self) -> Option<&String> {
        self.sync_note.as_ref()
    }

    pub(crate) fn note_mut(&mut self) -> &mut Option<String> {
        &mut self.sync_note
    }

    pub(crate) fn close_note(&mut self) {
        self.sync_note = None;
    }

    /// Says `note` in the status bar until it is closed.
    pub(crate) fn say(&mut self, note: String) {
        self.sync_note = Some(note);
    }

    pub(crate) fn new() -> Self {
        Self {
            loaded: false,
            indexing: false,
            watch: None,
            pending_sources: Vec::new(),
            sync_note: None,
            index: Default::default(),
            looked: Default::default(),
            opening: Vec::new(),
            private_files: Default::default(),
            reading: readers::Readers::default(),
            restore: None,
            session_files_gone: false,
        }
    }
}
