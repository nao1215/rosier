//! Files and folders given on the command line or dropped on the window.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::Context;

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::i18n;
use crate::ingest::Ingest;
use crate::input::Input;
use crate::jobs;
use crate::library::{Fresh, Library, Scope};
use crate::pane::Compared;
use crate::private_mode::{Origin, PrivateMode};
use crate::session::Session;
use crate::viewer::Asked;

/// Files given from outside that open in a pane once the library has them.
pub(super) struct Opening {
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
}

/// What was dropped, as the disk says.
///
/// Sources and files are kept by their canonical path (/private/var on macOS, \\?\C:\ on
/// Windows), so these are looked up the same way.
pub(crate) struct Dropped {
    dirs: Vec<PathBuf>,
    folders_as_given: Vec<PathBuf>,
    files: Vec<PathBuf>,
    /// Whether several files were given, also when one is left of them.
    several: bool,
    /// The files as they are now.
    now: Vec<rosier_media::media::Entry>,
    /// The picture of the board that it is, to compare it with others.
    compared: Option<Compared>,
    /// When it was dropped or picked. A folder dropped in private mode goes
    /// with it, also when the mode changed while it was looked at.
    origin: Origin,
}

/// The pictures, videos and books among `paths`, by the path the library keeps them
/// by and in its order.
fn given_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    let files = paths.iter().filter(|p| p.is_file() && rosier_media::media::kind_of(p).is_some());
    let mut files: Vec<PathBuf> = files.map(|f| rosier_media::media::canonical_or_original(f)).collect();
    files.sort_by(|a, b| rosier_media::media::natural_cmp(a, b));
    files.dedup();
    files
}

impl Opening {
    fn new(files: Vec<PathBuf>, pane: usize) -> Self {
        let several = files.len() > 1;
        Self { files, several, pane, looking: None, read: false, compared: None }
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
        (!found.is_empty() && (self.read || found.len() == self.files.len())).then_some(found)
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

impl crate::viewer::Viewer {
    /// Opens `paths`, given to the rosier that runs by the system (the Finder's
    /// "Open With").
    pub(crate) fn open_given(
        &mut self,
        private: &PrivateMode,
        input: &mut Input,
        ingest: &mut Ingest,
        paths: &[PathBuf],
        cx: &mut Context<Rosier>,
    ) {
        self.look_at_dropped(private, input, ingest, paths, None, true, cx);
    }

    /// Takes files or folders dropped on the window, or on pane `pane`, once the disk has said
    /// what they are. A drive that is asleep or gone takes a while to.
    pub(crate) fn dropped(
        &mut self,
        private: &PrivateMode,
        input: &mut Input,
        ingest: &mut Ingest,
        paths: &[PathBuf],
        pane: Option<usize>,
        cx: &mut Context<Rosier>,
    ) {
        self.look_at_dropped(private, input, ingest, paths, pane, false, cx);
    }

    /// `dropped`. `given` by the system, a file opens from the first screen too.
    #[expect(clippy::too_many_arguments, reason = "it borrows each owner it uses on its own")]
    fn look_at_dropped(
        &mut self,
        private: &PrivateMode,
        input: &mut Input,
        ingest: &mut Ingest,
        paths: &[PathBuf],
        pane: Option<usize>,
        given: bool,
        cx: &mut Context<Rosier>,
    ) {
        let (paths, origin) = (paths.to_vec(), private.origin());
        let id = input.next_drop();
        ingest.opening.push(Opening::looked_at(pane.unwrap_or(self.panes.focused()), id));
        let gate = crate::probe::gate("drop");
        let look = async move {
            gate.pass().await;
            Dropped::look(&paths).asked_in(origin)
        };
        jobs::run(cx, look, move |this, dropped, cx| {
            let waits = this.base.ingest.opening.iter().position(|o| o.looking == Some(id));
            let waits = waits.map(|k| this.base.ingest.opening.remove(k).pane);
            // One dropped there before, on a slower drive, is not to come after it.
            // One with nothing in it for rosier changes nothing.
            if !(dropped.files.is_empty() && dropped.dirs.is_empty()) {
                this.base.ingest.opening.retain(|o| waits != Some(o.pane) || o.looking.is_none_or(|other| other > id));
            }
            // Dropped in private mode, it is not for what comes after that.
            if !origin.is_public() && this.base.record.private().origin() != origin {
                return;
            }
            // The first screen asks for folders. A file opens all the same, as one
            // given at the start does.
            if given && this.base.nav.onboarding() && !dropped.files.is_empty() {
                this.screens().go(crate::navigation::To::Browse, cx);
            }
            match waits {
                Some(ix) => {
                    // Files open in the pane that had the keys at the drop.
                    let pane = pane.map(|_| ix).or((!dropped.files.is_empty()).then_some(ix));
                    this.take_dropped(dropped, pane, true, cx);
                }
                // Something else was opened there since. A folder joins the library all
                // the same.
                None => this.take_dropped(Dropped { files: Vec::new(), ..dropped }, None, false, cx),
            }
        });
    }
}

impl Rosier {
    /// Does not put the last session's panes back, as files given open in place of
    /// them.
    fn leave_last_session(&mut self) {
        if let Some(s) = self.base.ingest.restore.take() {
            // The board's window would lie over the file that was asked for. It waits for
            // the next start, and the board beside the library comes with that.
            self.boards.stand.wait(s.board, &s.board_side);
            self.viewer.came_back.none_does();
        }
    }

    /// Takes the view and the settings of the last session. Its panes open once
    /// the library is read.
    pub(crate) fn take_last_session(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = Session::load(&self.base.home.session(), self.session()) {
            self.base.record.session_was(s.to_text());
            self.base.window.was_placed(s.window.clone());
            self.apply_view(&s);
            let s = Session { in_player: s.in_player && !s.settings.start_in_library, ..s };
            if s.in_player {
                self.check_session_files(&s, cx);
            }
            self.base.ingest.restore = Some(s);
        }
    }

    /// Notes the files given on the command line, or that what was given is not
    /// there.
    pub(crate) fn take_given(&mut self, initial: &[PathBuf]) {
        // A file on the command line (a double-click) opens in the viewer
        // once its folder is indexed, instead of the last session's panes.
        let files = given_files(initial);
        // Asked for what is not there: the library says so, in place of the last
        // session's pictures.
        if let Some(gone) = initial.first().filter(|_| !initial.iter().any(|p| p.exists())) {
            if let Some(s) = &mut self.base.ingest.restore {
                s.in_player = false;
            }
            let name = gone.file_name().unwrap_or(gone.as_os_str()).to_string_lossy().into_owned();
            let note = if self.base.settings.hide_file_names {
                i18n::t("pane.reason_missing").to_string()
            } else {
                i18n::tf("status.source_missing", &[("name", name)])
            };
            self.base.ingest.say(note);
        }
        if !files.is_empty() {
            self.leave_last_session();
            self.base.ingest.opening.push(Opening::new(files, 0));
        }
    }

    /// Shows the picture or book decoded since rosier started (see `Early`)
    /// from the first frame on, alone in its list.
    ///
    /// The rest of its folder comes with the library. Waiting for the database
    /// and the folder's list first cost one or two frames. A book in the
    /// library waits for it all the same, to open where it was left.
    pub(crate) fn show_early(&mut self, cx: &mut Context<Self>) {
        // Several files wait for the list of them.
        let (Some(early), Some([file])) =
            (self.viewer.early(), self.base.ingest.opening.first().map(|o| o.files.as_slice()))
        else {
            return;
        };
        let Some(outside) = early.outside() else { return self.show_alone(&file.clone(), cx) };
        let file = file.clone();
        jobs::wait(cx, async move { outside.recv().await == Ok(true) }, move |this, is_outside, cx| {
            let waits = this.base.ingest.opening.iter().any(|o| o.files == [file.clone()]);
            if is_outside && waits && this.base.lib.entries().is_empty() {
                this.show_alone(&file, cx);
            }
        });
    }

    /// Shows `file`, waiting to open, as the only one there is.
    fn show_alone(&mut self, file: &std::path::Path, cx: &mut Context<Self>) {
        let Some(entry) = rosier_media::media::entry(file.to_path_buf(), || std::fs::metadata(file).ok()) else {
            return;
        };
        let index = crate::library::Index::build(&[], crate::library::visit_entries(vec![entry]));
        self.replace_library(Fresh::Files(index), None, cx);
    }

    /// Opens the files given that the library has now.
    pub(crate) fn open_ready(&mut self, cx: &mut Context<Self>) {
        // Each in its own pane, and the one given last has the keys.
        for o in self.base.ingest.take_ready(&self.base.lib) {
            if let Some(files) = o.found(&self.base.lib) {
                let ix = o.pane.min(self.viewer.panes.len() - 1);
                self.play(ix, Asked::Given { files, several: o.several, compared: o.compared }, cx);
            }
        }
    }

    /// Takes what was dropped on the window, or on pane `pane`.
    ///
    /// A folder is shown in the library (added first if it is new). A picture,
    /// video or book opens in `pane` or the focused one. One from outside the
    /// library opens with its folder, which is only looked at (see `looked`).
    /// Without `show` a folder is only added.
    pub(crate) fn take_dropped(&mut self, dropped: Dropped, pane: Option<usize>, show: bool, cx: &mut Context<Self>) {
        // The first screen lists the folders to add, in the order dropped
        // (the list leaves out repeats). It takes folders only. A picture
        // dropped there brought in its whole folder, more than was chosen.
        // It shows them as the user dropped them.
        if self.base.nav.onboarding() {
            self.folders_picked(dropped.folders_as_given, dropped.origin, cx);
            return;
        }
        let Dropped { dirs, files, now, several, compared, origin, .. } = dropped;
        // As it was when it was dropped.
        let private = !origin.is_public();
        let covered = |p: &std::path::Path| self.base.lib.source_of(p).is_some();
        // In private mode not a folder that holds a library folder. Adding
        // it would take that folder's files over, and the parent would stay
        // in the library for good. It is shown as far as the library has it.
        let holds_source = |d: &std::path::Path| self.base.lib.sources().iter().any(|s| s.path.starts_with(d));
        // One that private mode added goes with it, unless it is added again after.
        let stays_out = |d: &std::path::Path| {
            if private {
                covered(d) || holds_source(d)
            } else {
                covered(d) && !self.base.record.private().in_private_source(&self.base.lib, d)
            }
        };
        let add: Vec<PathBuf> = dirs.iter().filter(|d| !stays_out(d)).cloned().collect();
        // A file the library has not seen: one outside it is looked at, one
        // in a library folder (saved there a moment ago) goes in first and
        // opens, as from the command line, without waiting for a rescan.
        let mut read = false;
        // What a folder only looked at holds leaves nothing on the disk, if that was
        // in private mode.
        let folders: Vec<PathBuf> =
            files.iter().filter(|f| !self.base.lib.holds(f)).filter_map(|f| f.parent()).map(PathBuf::from).collect();
        if private {
            self.base.record.private_mut().files_mut().give(folders, &files);
        } else {
            // What private mode gave one opened then is not for it now, nor for another of its
            // folders, which is no longer private once the folder is not.
            let private = self.base.record.private().files();
            let in_folders =
                |p: &PathBuf| files.contains(p) || p.parent().is_some_and(|d| folders.iter().any(|f| f == d));
            let looked = self.base.lib.entries().iter().filter(|e| !crate::library::kept(e.id)).map(|e| &e.path);
            let was: Vec<PathBuf> = looked.filter(|p| in_folders(p) && private.has(p, || false)).cloned().collect();
            self.base.lib.forget_looked_at(&was);
            self.base.record.private_mut().files_mut().give_in_public(&folders, &files);
        }
        if !files.is_empty() {
            // Given while the library is read for the first time.
            self.leave_last_session();
            let ix = pane.unwrap_or(self.viewer.panes.focused());
            // One only looked at is read again when it was written over since.
            let now: HashMap<&std::path::Path, _> = now.iter().map(|e| (e.path.as_path(), e)).collect();
            let as_it_was = |i: &EntryIx| {
                let e = &self.base.lib.entries()[*i];
                crate::library::kept(e.id) || now.get(e.path.as_path()).is_some_and(|now| now.same_version(e))
            };
            let found: Vec<EntryIx> = files.iter().filter_map(|f| self.base.lib.find(f)).filter(as_it_was).collect();
            if found.len() == files.len() {
                self.play(ix, Asked::Given { files: found, several, compared }, cx);
            } else {
                read = true;
                // What was dropped there later is still looked at.
                self.base.ingest.opening.retain(|o| o.pane != ix || o.looking.is_some());
                self.base.ingest.opening.push(Opening { several, compared, ..Opening::new(files, ix) });
            }
        } else if let Some(dir) = dirs.first().filter(|_| show) {
            // Left as Esc leaves the player.
            self.screens().go(crate::navigation::To::Browse, cx);
            self.viewer.pick_for(pane, pane.is_some());
            self.set_scope(Scope::Folder(dir.clone()), cx);
        }
        // In private mode a drop leaves no trace: what it added to the
        // library is forgotten when rosier quits.
        if private {
            self.base.record.private_mut().files_mut().add(&add);
        } else {
            self.base.record.private_mut().files_mut().keep(add.clone());
        }
        if !add.is_empty() || read {
            self.load_library(add, cx);
        }
        cx.notify();
    }
}

impl crate::app::Ingest {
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

    /// Whether `lib` has files that wait.
    pub(crate) fn some_ready(&self, lib: &Library) -> bool {
        self.opening.iter().any(|o| o.found(lib).is_some())
    }

    /// Whether the disk is still asked about something that was dropped.
    #[cfg(any(test, feature = "devtools"))]
    pub(crate) fn looks_at_drops(&self) -> bool {
        self.opening.iter().any(|o| o.looking.is_some())
    }
}
