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

pub(crate) use given::{Dropped, given_files};
pub(crate) use given::{Opening, ReadyOpen};
pub(crate) use library::{Early, MarksOf, Read, index_error, let_go_of_private, marks_on_looked_at};
pub(crate) use readers::Wanted;
pub(crate) use rescan::{Before, ReadBack, rescan_error, same_sources};
pub(crate) use sources::name_in_log;

pub(crate) struct Ingest {
    /// True once the index has been read the first time.
    loaded: bool,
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

    /// Whether the folders are read.
    #[cfg(test)]
    pub(crate) fn scanning(&self) -> bool {
        self.scanning
    }

    /// The last session, while it waits for the library to put the panes back.
    pub(crate) fn last_session(&self) -> Option<&Session> {
        self.restore.as_ref()
    }

    /// Has the last session's panes put back once the library is read.
    pub(crate) fn wait_with(&mut self, session: Session) {
        self.restore = Some(session);
    }

    /// Has the last session stay in the library, as what it showed is not there.
    pub(crate) fn last_session_in_library(&mut self) {
        if let Some(s) = &mut self.restore {
            s.in_player = false;
        }
    }

    /// Folders picked during onboarding, to add once it is over.
    pub(crate) fn pick_source(&mut self, path: PathBuf) {
        if !self.pending_sources.contains(&path) {
            self.pending_sources.push(path);
        }
    }

    /// Takes the folders picked during onboarding.
    pub(crate) fn take_picked_sources(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.pending_sources)
    }

    /// Whether the database or the folders are being read, `reads_library` being whether the
    /// database is (see `Record::reads_library`).
    pub(crate) fn is_reading(&self, reads_library: bool) -> bool {
        reads_library || self.scanning
    }

    /// Takes the files that the library has now. The others wait on.
    /// The files that can open now, each with the pane of `panes` it opens in. Those found
    /// by `find_ready` are not looked for again.
    pub(crate) fn take_ready(&mut self, lib: &Library, panes: usize) -> Vec<ReadyOpen> {
        let mut ready = Vec::new();
        for mut o in std::mem::take(&mut self.opening) {
            if o.found.is_none() && o.looking.is_none() {
                o.found = o.found(lib);
            }
            if o.found.is_some() {
                ready.extend(o.ready(lib, panes));
            } else {
                self.opening.push(o);
            }
        }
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
