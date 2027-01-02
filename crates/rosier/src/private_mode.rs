//! Private mode (Ctrl+Shift+N), and what came in through it. It is the one owner of both: the
//! saver, the session and the library ask it, and none of them keeps a flag of its own.
//!
//! What private mode keeps back is history: where videos and books stopped, what was opened and
//! watched, the lists looked at, and all of the folders and files that came in through it.
//! Marks the user gives to files of the library (stars, hearts, tags, turns) are kept, and so are
//! the settings.

mod files;

use std::path::Path;

use crate::library::{Library, Marked, Scope, Trace};

pub(crate) use files::PrivateFiles;

/// What private mode let through to be saved. Only this module makes one, so what is saved has
/// been asked about here.
pub(crate) struct Cleared<T>(T);

/// The time in private mode a piece of work was asked for in, or none. What it
/// finds later goes by this, not by the mode at the time it comes back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Origin(Option<u64>);

impl Origin {
    /// Asked for outside private mode.
    #[cfg(test)]
    pub(crate) fn public() -> Self {
        Self(None)
    }

    pub(crate) fn is_public(self) -> bool {
        self.0.is_none()
    }
}

/// Which way private mode was just turned, and the time in it that ends or starts.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turned {
    Entered(Origin),
    Left(Origin),
}

impl Turned {
    /// Whether private mode is on after the turn.
    pub(crate) fn into_private(self) -> bool {
        matches!(self, Self::Entered(_))
    }
}

/// Leave to keep a trace of a file on the disk or in the database: a picture
/// made of it, a clip cut from it, what was read from it. Only
/// `PrivateMode::leaves` gives one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Leaves(());

impl<T> Cleared<T> {
    pub(crate) fn into_inner(self) -> T {
        self.0
    }
}

#[derive(Default)]
pub(crate) struct PrivateMode {
    /// Off at every start.
    on: bool,
    /// How often it came on.
    spell: u64,
    /// The library list open when private mode came on.
    ///
    /// The session keeps it, not a folder looked at in private mode, until the list is changed
    /// with private mode off.
    public_scope: Option<Scope>,
    files: PrivateFiles,
    /// The tags made in private mode since the start.
    tags: Vec<String>,
}

impl PrivateMode {
    pub(crate) fn on(&self) -> bool {
        self.on
    }

    /// Which time in private mode this is. None is outside it.
    pub(crate) fn spell(&self) -> Option<u64> {
        self.on.then_some(self.spell)
    }

    /// What work asked for now comes from.
    pub(crate) fn origin(&self) -> Origin {
        Origin(self.spell())
    }

    /// Whether what was asked for in `origin`, of the file at `path`, may leave
    /// a trace. Not in private mode, not from a pane opened in it
    /// (`opened_private`), and not of a folder that came in through it.
    pub(crate) fn leaves(&self, origin: Origin, opened_private: bool, lib: &Library, path: &Path) -> Option<Leaves> {
        (origin.is_public() && !opened_private && !self.in_private_source(lib, path)).then_some(Leaves(()))
    }

    /// Turns private mode on, with the library on `list`, or off.
    pub(crate) fn turn(&mut self, list: &Scope) -> Turned {
        if self.on {
            let was = self.origin();
            self.leave_private();
            Turned::Left(was)
        } else {
            self.go_private(list);
            Turned::Entered(self.origin())
        }
    }

    /// Turns private mode on, with the library on `list`.
    pub(crate) fn go_private(&mut self, list: &Scope) {
        self.on = true;
        self.spell += 1;
        // Kept from an earlier private spell if the list has not been changed in public since.
        self.public_scope.get_or_insert_with(|| list.clone());
    }

    pub(crate) fn leave_private(&mut self) {
        self.on = false;
    }

    /// The list that was open when private mode came on, for the session.
    pub(crate) fn public_scope(&self) -> Option<&Scope> {
        self.public_scope.as_ref()
    }

    pub(crate) fn public_scope_mut(&mut self) -> Option<&mut Scope> {
        self.public_scope.as_mut()
    }

    /// The user chose another list outside private mode.
    pub(crate) fn forget_public_scope(&mut self) {
        self.public_scope = None;
    }

    /// What of `marked` is saved. History stays out while the mode is on, and for what came in
    /// through it. A name typed for a kept search stays out while the mode is on. What is only
    /// looked at, from outside the library, is never saved.
    pub(crate) fn clear(&self, marked: Marked, lib: &Library) -> Option<Cleared<Marked>> {
        if !marked.lasts() {
            return None;
        }
        let private_source = || marked.path_in(lib).is_some_and(|p| self.in_private_source(lib, p));
        let saved = match marked.mark().trace() {
            // What takes a trace away leaves none (decided 2027-01-01).
            Trace::History if marked.erases() => true,
            Trace::History => !self.on && !private_source(),
            Trace::Name => !self.on,
            Trace::Edit => true,
        };
        saved.then_some(Cleared(marked))
    }

    /// `marked` was given now. Given in private mode to a file only looked at, however it was
    /// reached, the file is private mode's own, so the library does not take the mark along when
    /// the file joins it later.
    pub(crate) fn took_mark(&mut self, marked: &Marked, lib: &Library) {
        if !marked.lasts()
            && self.on
            && let Some(path) = marked.path_in(lib)
        {
            self.files.give(Vec::new(), &[path.to_path_buf()]);
        }
    }

    pub(crate) fn files(&self) -> &PrivateFiles {
        &self.files
    }

    pub(crate) fn files_mut(&mut self) -> &mut PrivateFiles {
        &mut self.files
    }

    /// Whether what a list needs counts, for a list opened in private mode or not as
    /// `opened_private` says. One opened in it counts only while it lasts, as what is read after it
    /// is saved.
    pub(crate) fn counts_list(&self, opened_private: bool) -> bool {
        self.on() || !opened_private
    }

    /// Whether `path` is known only through private mode.
    pub(crate) fn in_private_source(&self, lib: &Library, path: &Path) -> bool {
        self.files.has(path, || lib.holds(path))
    }

    /// Whether the list `scope` may be kept for the next start. One that names a folder or a tag
    /// that only private mode knows of may not, as they are forgotten on quit. The match has no
    /// catch-all arm, so a new kind of list has to say.
    pub(crate) fn keeps_scope(&self, lib: &Library, scope: &Scope) -> bool {
        match scope {
            Scope::Folder(d) => !self.in_private_source(lib, d),
            Scope::Tag(Some(name)) => !self.tags.contains(name),
            Scope::Tag(None)
            | Scope::All
            | Scope::Favorites
            | Scope::Boards
            | Scope::Scenes
            | Scope::Unfinished
            | Scope::Rated
            | Scope::Continue
            | Scope::Hidden => true,
        }
    }

    /// The tags made in private mode since the start.
    pub(crate) fn tags(&self) -> &[String] {
        &self.tags
    }

    /// A tag `name` is made now. One made in private mode is remembered, to be forgotten.
    pub(crate) fn tag_made(&mut self, name: &str) {
        if self.on {
            self.tags.push(name.into());
        } else {
            // Made again outside private mode, after one of the same name went: the library's.
            self.tags.retain(|n| n != name);
        }
    }

    /// The tag `name` was deleted. One of the same name made after it is not private mode's.
    pub(crate) fn tag_gone(&mut self, name: &str) {
        self.tags.retain(|n| n != name);
    }

    /// A tag was renamed.
    pub(crate) fn tag_renamed(&mut self, from: &str, to: &str) {
        self.tags.iter_mut().filter(|n| **n == from).for_each(|n| *n = to.into());
    }
}

#[cfg(test)]
mod leaves_tests {
    use super::*;
    use std::path::PathBuf;

    /// Every mode, time asked, pane and folder: a trace only outside private mode, asked for
    /// outside it, from a pane opened outside it, of a folder that did not come in through it.
    #[test]
    fn a_trace_is_left_only_when_nothing_private_had_a_part() {
        let lib = Library::default();
        let (public_dir, private_dir) = (PathBuf::from("/photos"), PathBuf::from("/secret"));
        for now_private in [false, true] {
            for asked_private in [false, true] {
                for opened_private in [false, true] {
                    for dir in [&public_dir, &private_dir] {
                        let mut mode = PrivateMode::default();
                        mode.files_mut().add(std::slice::from_ref(&private_dir));
                        if asked_private {
                            mode.go_private(&Scope::All);
                        }
                        let origin = mode.origin();
                        if now_private != asked_private {
                            if now_private { mode.go_private(&Scope::All) } else { mode.leave_private() }
                        }
                        let left = mode.leaves(origin, opened_private, &lib, &dir.join("a.jpg")).is_some();
                        let expected = !asked_private && !opened_private && *dir == public_dir;
                        assert_eq!(
                            left, expected,
                            "now {now_private} asked {asked_private} pane {opened_private} {dir:?}"
                        );
                    }
                }
            }
        }
        assert_eq!(PrivateMode::default().origin(), Origin::public(), "asked for outside private mode");
    }
}
