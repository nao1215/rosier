//! What is still being read, and the files that wait for the library.

use std::path::PathBuf;

use super::given::Opening;
use super::{private, readers, rescan};
use crate::session::Session;
use crate::watch;

pub(crate) struct Ingest {
    /// True once the index has been read the first time.
    pub(crate) loaded: bool,
    /// True while the database is read or sources are rescanned.
    pub(crate) indexing: bool,
    /// Watches the sources for changes on disk.
    pub(crate) watch: Option<watch::Watch>,
    /// Folders picked during onboarding, not yet added.
    pub(crate) pending_sources: Vec<PathBuf>,
    pub(crate) sync_note: Option<String>,
    pub(crate) index: rescan::IndexReads,
    /// The folders of files opened from outside the library, with their files
    /// (without subfolders), to step through while rosier runs.
    ///
    /// They are not the library's, and rosier does not list, watch or save them
    /// (`library::with_visit`).
    pub(crate) looked: crate::library::Looked,
    /// The files given from outside that wait for the library to have them, one for
    /// each pane they are to open in.
    pub(super) opening: Vec<Opening>,
    pub(crate) private_files: private::PrivateFiles,
    /// What is read from the files in the background.
    pub(crate) reading: readers::Readers,
    /// The last session, waiting for the library to put the panes back.
    pub(crate) restore: Option<Session>,
    /// The last session's files are all gone. This is checked in the background
    /// at start, as stat can block on a drive that is unplugged or asleep.
    pub(super) session_files_gone: bool,
}

impl Ingest {
    pub(super) fn new() -> Self {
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
