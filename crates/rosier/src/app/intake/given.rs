//! Files and folders given on the command line or dropped on the window, as they open.

use crate::app::Rosier;
use crate::entries::EntryIx;
use crate::i18n;
use crate::ingest::{Dropped, given_files};
use crate::jobs;
use crate::library::{Fresh, Scope};
use crate::session::Session;
use crate::viewer::Asked;
use gpui::Context;
use std::collections::HashMap;
use std::path::PathBuf;

impl Rosier {
    /// Does not put the last session's panes back, as files given open in place of
    /// them.
    fn leave_last_session(&mut self) {
        if let Some(s) = self.ingest.take_last_session() {
            // The board's window would lie over the file that was asked for. It waits for
            // the next start, and the board beside the library comes with that.
            self.boards.stand.wait(s.board, &s.board_side);
            self.viewer.came_back.none_does();
        }
    }

    /// Takes the view and the settings of the last session. Its panes open once
    /// the library is read.
    pub(crate) fn take_last_session(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = Session::load(&self.home.session(), self.session()) {
            self.record.session_was(s.to_text());
            self.window.was_placed(s.window.clone());
            self.apply_view(&s);
            let s = Session { in_player: s.in_player && !s.settings.start_in_library, ..s };
            if s.in_player {
                crate::app::restore::check_session_files(&s, cx);
            }
            self.ingest.wait_with(s);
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
            self.ingest.last_session_in_library();
            let name = gone.file_name().unwrap_or(gone.as_os_str()).to_string_lossy().into_owned();
            let note = if self.settings.hide_file_names {
                i18n::t("pane.reason_missing").to_string()
            } else {
                i18n::tf("status.source_missing", &[("name", name)])
            };
            self.ingest.say(note);
        }
        if !files.is_empty() {
            self.leave_last_session();
            self.ingest.open_when_read(files, 0);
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
        let (Some(early), Some([file])) = (self.viewer.early(), self.ingest.first_waiting()) else {
            return;
        };
        let Some(outside) = early.outside() else { return self.show_alone(&file.clone(), cx) };
        let file = file.clone();
        jobs::wait(cx, async move { outside.recv().await == Ok(true) }, move |this, is_outside, cx| {
            let waits = this.ingest.waits_alone(&file);
            if is_outside && waits && this.lib.entries().is_empty() {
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
        for o in self.ingest.take_ready(&self.lib, self.viewer.panes.len()) {
            let asked = crate::viewer::Asked::Given { files: o.files, several: o.several, compared: o.compared };
            self.play(o.pane, asked, cx);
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
        if self.nav.onboarding() {
            self.folders_picked(dropped.folders_as_given, dropped.origin, cx);
            return;
        }
        let Dropped { dirs, files, now, several, compared, origin, .. } = dropped;
        // As it was when it was dropped.
        let private = !origin.is_public();
        let covered = |p: &std::path::Path| self.lib.source_of(p).is_some();
        // In private mode not a folder that holds a library folder. Adding
        // it would take that folder's files over, and the parent would stay
        // in the library for good. It is shown as far as the library has it.
        let holds_source = |d: &std::path::Path| self.lib.sources().iter().any(|s| s.path.starts_with(d));
        // One that private mode added goes with it, unless it is added again after.
        let stays_out = |d: &std::path::Path| {
            if private {
                covered(d) || holds_source(d)
            } else {
                covered(d) && !self.record.private().in_private_source(&self.lib, d)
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
            files.iter().filter(|f| !self.lib.holds(f)).filter_map(|f| f.parent()).map(PathBuf::from).collect();
        if private {
            self.record.private_mut().files_mut().give(folders, &files);
        } else {
            // What private mode gave one opened then is not for it now, nor for another of its
            // folders, which is no longer private once the folder is not.
            let private = self.record.private().files();
            // Looked up once for each file looked at, all of a folder's. Thousands may be dropped at
            // once, and are looked up in sets then. A few are compared as they are: hashing a path
            // costs more than comparing it with one or two.
            let many = files.len() + folders.len() > 16;
            let (given, dirs): (std::collections::HashSet<&PathBuf>, std::collections::HashSet<&std::path::Path>) =
                if many {
                    (files.iter().collect(), folders.iter().map(PathBuf::as_path).collect())
                } else {
                    Default::default()
                };
            let in_folders = |p: &PathBuf| {
                let dir = p.parent();
                if many {
                    given.contains(p) || dir.is_some_and(|d| dirs.contains(d))
                } else {
                    files.contains(p) || dir.is_some_and(|d| folders.iter().any(|f| f == d))
                }
            };
            let looked = self.lib.entries().iter().filter(|e| !crate::library::kept(e.id)).map(|e| &e.path);
            let was: Vec<PathBuf> = looked.filter(|p| in_folders(p) && private.has(p, || false)).cloned().collect();
            self.lib.forget_looked_at(&was);
            self.record.private_mut().files_mut().give_in_public(&folders, &files);
        }
        if !files.is_empty() {
            // Given while the library is read for the first time.
            self.leave_last_session();
            let ix = pane.unwrap_or(self.viewer.panes.focused());
            // One only looked at is read again when it was written over since.
            let now: HashMap<&std::path::Path, _> = now.iter().map(|e| (e.path.as_path(), e)).collect();
            let as_it_was = |i: &EntryIx| {
                let e = &self.lib.entries()[*i];
                crate::library::kept(e.id) || now.get(e.path.as_path()).is_some_and(|now| now.same_version(e))
            };
            let found: Vec<EntryIx> = files.iter().filter_map(|f| self.lib.find(f)).filter(as_it_was).collect();
            if found.len() == files.len() {
                self.play(ix, Asked::Given { files: found, several, compared }, cx);
            } else {
                read = true;
                // What was dropped there later is still looked at.
                self.ingest.open_dropped_when_read(files, ix, several, compared);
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
            self.record.private_mut().files_mut().add(&add);
        } else {
            self.record.private_mut().files_mut().keep(add.clone());
        }
        if !add.is_empty() || read {
            self.load_library(add, cx);
        }
        cx.notify();
    }
}

/// Opens `paths`, given to the rosier that runs by the system (the Finder's "Open With").
pub(crate) fn open_given(app: &mut Rosier, paths: &[PathBuf], cx: &mut Context<Rosier>) {
    look_at_dropped(app, paths, None, true, cx);
}

/// Takes files or folders dropped on the window, or on pane `pane`, once the disk has said what
/// they are. A drive that is asleep or gone takes a while to.
pub(crate) fn dropped(app: &mut Rosier, paths: &[PathBuf], pane: Option<usize>, cx: &mut Context<Rosier>) {
    look_at_dropped(app, paths, pane, false, cx);
}

/// `dropped`. `given` by the system, a file opens from the first screen too.
fn look_at_dropped(app: &mut Rosier, paths: &[PathBuf], pane: Option<usize>, given: bool, cx: &mut Context<Rosier>) {
    let (paths, origin) = (paths.to_vec(), app.record.private().origin());
    let id = app.input.next_drop();
    app.ingest.begin_drop(id, pane.unwrap_or(app.viewer.panes.focused()));
    let gate = crate::probe::gate("drop");
    let look = async move {
        gate.pass().await;
        Dropped::look(&paths).asked_in(origin)
    };
    jobs::run(cx, look, move |this: &mut Rosier, dropped, cx| {
        let waits = this.ingest.finish_drop(id, &dropped);
        // Dropped in private mode, it is not for what comes after that.
        if !origin.is_public() && this.record.private().origin() != origin {
            return;
        }
        // The first screen asks for folders. A file opens all the same, as one
        // given at the start does.
        if given && this.nav.onboarding() && !dropped.files.is_empty() {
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
