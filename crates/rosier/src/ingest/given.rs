//! Files and folders given on the command line or dropped on the window.

use std::path::PathBuf;

use crate::entries::EntryIx;
use crate::library::Library;
use crate::pane::Compared;
use crate::private_mode::Origin;

/// Files given from outside that open in a pane once the library has them.
pub(crate) struct Opening {
    /// In the library's order. Several are a list of their own.
    pub(super) files: Vec<PathBuf>,
    /// Whether several were given, also when one is left of them.
    pub(super) several: bool,
    pub(super) pane: usize,
    /// The number of the drop, while the disk is asked what it is. `files` is empty then.
    pub(super) looking: Option<u64>,
    /// A read of the library that took them in is over, so one still missing is not
    /// there.
    pub(super) read: bool,
    pub(super) compared: Option<Compared>,
    /// What `files` are in the library, as found when the library was last taken in. Only
    /// until the owners follow it.
    pub(super) found: Option<Vec<EntryIx>>,
}

/// Files given from outside that can open now, and the pane they open in.
pub(crate) struct ReadyOpen {
    pub(crate) pane: usize,
    pub(crate) files: Vec<EntryIx>,
    pub(crate) several: bool,
    pub(crate) compared: Option<Compared>,
}

/// What was dropped, as the disk says.
///
/// Sources and files are kept by their canonical path (/private/var on macOS, \\?\C:\ on
/// Windows), so these are looked up the same way.
pub(crate) struct Dropped {
    pub(crate) dirs: Vec<PathBuf>,
    pub(crate) folders_as_given: Vec<PathBuf>,
    pub(crate) files: Vec<PathBuf>,
    /// Whether several files were given, also when one is left of them.
    pub(crate) several: bool,
    /// The files as they are now.
    pub(crate) now: Vec<rosier_media::media::Entry>,
    /// The picture of the board that it is, to compare it with others.
    pub(crate) compared: Option<Compared>,
    /// When it was dropped or picked. A folder dropped in private mode goes
    /// with it, also when the mode changed while it was looked at.
    pub(crate) origin: Origin,
}

/// The pictures, videos and books among `paths`, by the path the library keeps them
/// by and in its order.
pub(crate) fn given_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let files = paths.iter().filter(|p| p.is_file() && rosier_media::media::kind_of(p).is_some());
    let mut files: Vec<PathBuf> = files.map(|f| rosier_media::media::canonical_or_original(f)).collect();
    files.sort_by(|a, b| rosier_media::media::natural_cmp(a, b));
    files.dedup();
    files
}

impl Opening {
    fn new(files: Vec<PathBuf>, pane: usize) -> Self {
        let several = files.len() > 1;
        Self { files, several, pane, looking: None, read: false, compared: None, found: None }
    }

    /// What was dropped on `pane`, while the disk is asked about it. Whatever else is opened
    /// there meanwhile takes its place, as it does of files being read.
    fn looked_at(pane: usize, id: u64) -> Self {
        Self { looking: Some(id), ..Self::new(Vec::new(), pane) }
    }

    /// Which entries of `lib` they are, once they can open. Several wait for each
    /// other until they are read.
    pub(super) fn found(&self, lib: &Library) -> Option<Vec<EntryIx>> {
        let found: Vec<EntryIx> = self.files.iter().filter_map(|f| lib.find(f)).collect();
        let ready = !found.is_empty() && (self.read || found.len() == self.files.len());
        if ready {
            crate::probe::count(crate::probe::Count::GivenFound);
        }
        ready.then_some(found)
    }

    /// Where they open among `panes`, with the files `lib` has of them, once it has them.
    pub(super) fn ready(self, lib: &Library, panes: usize) -> Option<ReadyOpen> {
        let files = match self.found {
            Some(files) => files,
            None => self.found(lib)?,
        };
        Some(ReadyOpen { pane: self.pane.min(panes - 1), files, several: self.several, compared: self.compared })
    }
}

impl Dropped {
    pub(crate) fn look(paths: &[PathBuf]) -> Self {
        let folders_as_given: Vec<PathBuf> = paths.iter().filter(|p| p.is_dir()).cloned().collect();
        let dirs = folders_as_given.iter().map(|p| rosier_media::media::canonical_or_original(p)).collect();
        let files = given_files(paths);
        let entry = |f: &PathBuf| rosier_media::media::entry(f.clone(), || std::fs::metadata(f).ok());
        let now = files.iter().filter_map(entry).collect();
        let several =
            paths.iter().filter(|p| rosier_media::media::kind_of(p).is_some() && !folders_as_given.contains(p));
        Dropped {
            dirs,
            several: several.count() > 1,
            folders_as_given,
            files,
            now,
            compared: None,
            origin: Origin::default(),
        }
    }

    /// Folders picked in the dialog, as if they were dropped.
    pub(crate) fn of_folders(paths: Vec<PathBuf>) -> Self {
        let dirs = paths.iter().map(|p| rosier_media::media::canonical_or_original(p)).collect();
        let (files, now) = (Vec::new(), Vec::new());
        Dropped { dirs, folders_as_given: paths, files, several: false, now, compared: None, origin: Origin::default() }
    }

    /// Taken as asked for in `origin`.
    pub(crate) fn asked_in(self, origin: Origin) -> Self {
        Dropped { origin, ..self }
    }

    pub(crate) fn compared(self, compared: Compared) -> Self {
        Dropped { compared: Some(compared), ..self }
    }
}

impl crate::app::Ingest {
    /// Drop `id` is to open in pane `pane` once the disk has said what it is.
    pub(crate) fn begin_drop(&mut self, id: u64, pane: usize) {
        self.opening.push(Opening::looked_at(pane, id));
    }

    /// The disk said what drop `id` is. Returns the pane it is still to open in, if nothing
    /// else was opened there since. A drop with something in it for rosier comes in place of
    /// the ones before it there that the disk has not answered for yet.
    pub(crate) fn finish_drop(&mut self, id: u64, dropped: &Dropped) -> Option<usize> {
        let waits = self.opening.iter().position(|o| o.looking == Some(id));
        let waits = waits.map(|k| self.opening.remove(k).pane);
        // One dropped there before, on a slower drive, is not to come after it.
        // One with nothing in it for rosier changes nothing.
        if !(dropped.files.is_empty() && dropped.dirs.is_empty()) {
            self.opening.retain(|o| waits != Some(o.pane) || o.looking.is_none_or(|other| other > id));
        }
        waits
    }

    /// Has `files` open in pane `pane` once the library has them.
    pub(crate) fn open_when_read(&mut self, files: Vec<PathBuf>, pane: usize) {
        self.opening.push(Opening::new(files, pane));
    }

    /// Has `files`, dropped on pane `pane`, open there once the library has them, in place of
    /// what waited to open there. What was dropped there later is still looked at.
    pub(crate) fn open_dropped_when_read(
        &mut self,
        files: Vec<PathBuf>,
        pane: usize,
        several: bool,
        compared: Option<Compared>,
    ) {
        self.opening.retain(|o| o.pane != pane || o.looking.is_some());
        self.opening.push(Opening { several, compared, ..Opening::new(files, pane) });
    }

    /// The files that wait to open first.
    pub(crate) fn first_waiting(&self) -> Option<&[PathBuf]> {
        self.opening.first().map(|o| o.files.as_slice())
    }

    /// Whether `file` waits to open alone.
    pub(crate) fn waits_alone(&self, file: &std::path::Path) -> bool {
        self.opening.iter().any(|o| o.files.len() == 1 && o.files[0] == file)
    }

    /// Something was chosen for pane `ix`, in place of files that wait to open there. Files from
    /// `outside` leave what was dropped there later and is still looked at.
    pub(crate) fn chosen_in(&mut self, ix: usize, outside: bool) {
        self.opening.retain(|o| o.pane != ix || outside && o.looking.is_some());
    }

    /// Pane `ix` took the place of the first.
    pub(crate) fn first_is_now(&mut self, ix: usize) {
        self.opening.retain(|o| o.pane != 0);
        self.opening.iter_mut().filter(|o| o.pane == ix).for_each(|o| o.pane = 0);
    }

    /// The panes changed. `now` says which place each has, if any.
    pub(crate) fn panes_are_now(&mut self, now: impl Fn(usize) -> Option<usize>) {
        self.opening.retain_mut(|o| now(o.pane).inspect(|ix| o.pane = *ix).is_some());
    }

    /// No file given until now opens any more.
    pub(crate) fn forget_given(&mut self) {
        self.opening.clear();
    }

    /// Whether a file that waits is to be compared with one of the board.
    pub(crate) fn compares(&self) -> bool {
        self.opening.iter().any(|o| o.compared.is_some())
    }

    /// Looks for the files that wait in `lib`, just taken in, and says whether some can open.
    /// `take_ready` takes those without looking again.
    pub(crate) fn find_ready(&mut self, lib: &Library) -> bool {
        let mut some = false;
        for o in &mut self.opening {
            o.found = o.found(lib);
            some |= o.found.is_some();
        }
        some
    }

    /// Whether the disk is still asked about something that was dropped.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn looks_at_drops(&self) -> bool {
        self.opening.iter().any(|o| o.looking.is_some())
    }
}
