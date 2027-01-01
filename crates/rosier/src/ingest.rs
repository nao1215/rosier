//! What is still being read, and the files that wait for the library.

use std::path::{Path, PathBuf};

use crate::library::Library;
use crate::note::{Note, Said};
use crate::session::Session;
use crate::watch;

mod given;
mod library;
mod readers;
mod rescan;
mod sources;

pub(crate) use given::Dropped;
use given::Opening;
pub(crate) use sources::name_in_log;

pub(crate) struct Ingest {
    /// True once the index has been read the first time.
    loaded: bool,
    /// How many reads of the database are under way.
    reads: usize,
    /// The folders are being read. It goes on when a read of the database ends.
    scanning: bool,
    /// The folders are not watched, for a test that says when they are read.
    #[cfg(test)]
    unwatched: bool,
    /// Watches the sources for changes on disk.
    watch: Option<watch::Watch>,
    /// Folders picked during onboarding, not yet added.
    pending_sources: Vec<PathBuf>,
    sync_note: Note,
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

    /// Stops watching the folders, also when the library was read and the watch began already.
    #[cfg(test)]
    pub(crate) fn unwatch(&mut self) {
        self.unwatched = true;
        self.watch = None;
    }

    /// How many reads of the database are under way, and whether the folders are read.
    #[cfg(test)]
    pub(crate) fn under_way(&self) -> (usize, bool) {
        (self.reads, self.scanning)
    }

    #[cfg(test)]
    pub(crate) fn last_session(&self) -> Option<&Session> {
        self.restore.as_ref()
    }

    /// Whether the database or the folders are being read.
    pub(crate) fn is_reading(&self) -> bool {
        self.reads_library() || self.scanning
    }

    /// Whether the library is being read from the database.
    pub(crate) fn reads_library(&self) -> bool {
        self.reads > 0
    }

    /// A read of the database begins.
    pub(crate) fn begin_read(&mut self) {
        self.reads += 1;
    }

    pub(crate) fn end_read(&mut self) {
        self.reads = self.reads.saturating_sub(1);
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
        self.sync_note.text()
    }

    /// Says `text` in the status bar until it is closed or taken back.
    pub(crate) fn say_note(&mut self, text: String) -> Said {
        self.sync_note.say(text)
    }

    /// Takes back what was `said`, unless something was said since. True when the bar changed.
    pub(crate) fn take_back_note(&mut self, said: Said) -> bool {
        self.sync_note.take_back(said)
    }

    pub(crate) fn close_note(&mut self) {
        self.sync_note.close();
    }

    /// Says `note` in the status bar until it is closed.
    pub(crate) fn say(&mut self, note: String) {
        let _ = self.sync_note.say(note);
    }

    pub(crate) fn new() -> Self {
        Self {
            loaded: false,
            reads: 0,
            scanning: false,
            #[cfg(test)]
            unwatched: false,
            watch: None,
            pending_sources: Vec::new(),
            sync_note: Note::default(),
            index: Default::default(),
            looked: Default::default(),
            opening: Vec::new(),
            reading: readers::Readers::default(),
            restore: None,
            session_files_gone: false,
        }
    }
}
