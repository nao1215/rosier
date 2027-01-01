//! The session file, which is written off the UI thread.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::session;

/// How long a write waits for another rosier to finish its own, before it is tried again later.
const WAIT_FOR_OTHER: Duration = Duration::from_secs(2);

/// What is to be in the session file. Only the last one given is written.
#[derive(Default)]
pub(crate) struct SessionFile {
    path: PathBuf,
    /// Held while the file is read and written.
    lock: PathBuf,
    /// With whether only its settings are to be written, over what the file has then.
    next: Mutex<Option<(String, bool)>>,
    /// The session as last written. Whoever writes holds it, so one write follows the other.
    written: Mutex<String>,
    /// Done between reading the file and writing it, for a test to have another write then.
    #[cfg(test)]
    after_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SessionFile {
    pub(super) fn new(home: &crate::home::Home) -> Self {
        Self { path: home.session(), lock: home.session_lock(), ..Self::default() }
    }

    /// The file was read as `text`.
    pub(super) fn was(&self, text: String) {
        *lock(&self.written) = text;
    }

    pub(super) fn give(&self, text: String, only_settings: bool) {
        let mut next = lock(&self.next);
        // One that is not only settings, still to be written, stays so: this one has its panes.
        let only = only_settings && next.as_ref().is_none_or(|(_, only)| *only);
        *next = Some((text, only));
    }

    /// Whether one is still to be written.
    pub(super) fn owes(&self) -> bool {
        lock(&self.next).is_some()
    }

    /// Writes the last one given, if it is not written yet. One that fails is given again, unless
    /// another came meanwhile.
    pub(crate) fn write(&self) {
        let mut written = lock(&self.written);
        // Not before the write under way is done, which this may take back.
        let Some((text, only)) = lock(&self.next).take().filter(|(text, _)| *text != *written) else { return };
        match self.write_over(&text, &written, only) {
            Ok(()) => *written = text,
            Err(e) => {
                log::warn!("writing {}: {e}", self.path.display());
                // A newer one that came meanwhile has this one's panes, and is written whole too.
                let mut next = lock(&self.next);
                match next.as_mut() {
                    Some((_, newer)) => *newer &= only,
                    None => *next = Some((text, only)),
                }
            }
        }
    }

    fn write_over(&self, text: &str, before: &str, only_settings: bool) -> std::io::Result<()> {
        // Another rosier that read the file before this one writes it would write over what this
        // one puts there. The lock is a file of its own, as the session is replaced.
        // A test's window closes after its folder was removed, which the lock would make again.
        #[cfg(test)]
        if self.path.parent().and_then(std::path::Path::parent).is_some_and(|d| !d.exists()) {
            return Ok(());
        }
        let _held = self.hold()?;
        let there = match std::fs::read_to_string(&self.path) {
            Ok(there) => there,
            // One that is not text is damaged. The start went on without it, and it is written anew.
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData) => {
                String::new()
            }
            // Written now, what another rosier has in it would be lost. It is tried again.
            Err(e) => return Err(e),
        };
        #[cfg(test)]
        if let Some(then) = lock(&self.after_read).take() {
            then();
        }
        let merged = session::with_changes_of_others(text, before, &there);
        // In private mode, what another rosier wrote since stays but for the settings.
        let new = if only_settings && !there.is_empty() { session::with_settings_of(&there, &merged) } else { merged };
        session::write(&self.path, &new)
    }

    /// Holds the lock beside the session until what is returned is dropped.
    fn hold(&self) -> std::io::Result<Option<std::fs::File>> {
        rosier_media::files::hold(&self.lock, WAIT_FOR_OTHER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosier_media::test_dir::TempDir;

    #[test]
    fn the_last_one_given_is_written_also_when_it_takes_the_one_before_back() {
        let dir = TempDir::new("session-file");
        let file = SessionFile::new(&crate::home::Home::at(dir.0.join("rosier.db")));
        let there = || std::fs::read_to_string(dir.0.join("session")).unwrap_or_default();
        for text in ["split 1\n", "split 2\n", "split 1\n"] {
            file.give(text.into(), false);
            file.write();
            assert_eq!(there(), text);
        }
        file.give("split 4\n".into(), false);
        file.give("split 1\n".into(), false);
        file.write();
        assert_eq!((there().as_str(), file.owes()), ("split 1\n", false));
    }

    #[test]
    fn one_that_cannot_be_written_is_tried_again() {
        let dir = TempDir::new("session-later");
        let path = dir.0.join("session");
        std::fs::create_dir(&path).unwrap();
        let file = SessionFile::new(&crate::home::Home::at(path.with_file_name("rosier.db")));
        file.give("split 2\n".into(), false);
        file.write();
        assert!(file.owes());
        std::fs::remove_dir(&path).unwrap();
        file.write();
        assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), file.owes()), ("split 2\n", false));
    }

    /// Two rosiers read the file before either writes it. Each has a setting of its own changed,
    /// and both are kept.
    #[test]
    fn two_that_read_before_either_writes_keep_both_changes() {
        let dir = TempDir::new("session-both");
        let path = dir.0.join("session");
        let was = "fade 1\nwheel zoom\n";
        std::fs::write(&path, was).unwrap();
        let [one, other] = [(); 2]
            .map(|()| std::sync::Arc::new(SessionFile::new(&crate::home::Home::at(path.with_file_name("rosier.db")))));
        [&one, &other].iter().for_each(|file| file.was(was.into()));
        let (read, wait) = std::sync::mpsc::channel();
        let (go, gone) = std::sync::mpsc::channel::<()>();
        *lock(&one.after_read) = Some(Box::new(move || {
            read.send(()).unwrap();
            gone.recv().unwrap();
        }));
        one.give("fade 0\nwheel zoom\n".into(), false);
        let first = std::thread::spawn({
            let one = one.clone();
            move || one.write()
        });
        wait.recv().unwrap();
        other.give("fade 1\nwheel pages\n".into(), false);
        let second = std::thread::spawn({
            let other = other.clone();
            move || other.write()
        });
        std::thread::sleep(Duration::from_millis(100));
        go.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(now.contains("fade 0\n") && now.contains("wheel pages\n"), "{now}");
        assert!(!one.owes() && !other.owes());
    }

    /// A setting changed in private mode is written over what the file has by then, and what
    /// another rosier wrote there meanwhile stays: the panes it had, where its window was.
    #[test]
    fn a_setting_saved_in_private_mode_leaves_the_rest_of_another() {
        let dir = TempDir::new("session-private");
        let path = dir.0.join("session");
        let was = "fade 1\npane-folder /a\nwindow 0 0 800 600 0\n";
        std::fs::write(&path, was).unwrap();
        let [one, other] = [(); 2].map(|()| SessionFile::new(&crate::home::Home::at(path.with_file_name("rosier.db"))));
        [&one, &other].iter().for_each(|file| file.was(was.into()));
        other.give("fade 1\npane-folder /b\nwindow 300 40 1200 800 1\n".into(), false);
        other.write();
        one.give("fade 0\npane-folder /a\nwindow 0 0 800 600 0\n".into(), true);
        one.write();
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(now.contains("fade 0\n") && now.contains("pane-folder /b\n"), "{now}");
        assert!(now.contains("window 300 40 1200 800 1\n"), "{now}");
    }

    /// The session asked for whole as private mode begins, and then a setting of private mode,
    /// are written whole: the panes it had stay.
    #[test]
    fn a_setting_after_a_whole_session_keeps_it_whole() {
        let dir = TempDir::new("session-whole");
        let path = dir.0.join("session");
        std::fs::write(&path, "fade 1\npane-folder /a\n").unwrap();
        let file = SessionFile::new(&crate::home::Home::at(path.with_file_name("rosier.db")));
        file.was("fade 1\npane-folder /a\n".into());
        file.give("fade 1\npane-folder /b\n".into(), false);
        file.give("fade 0\npane-folder /b\n".into(), true);
        file.write();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "fade 0\npane-folder /b\n");
    }

    /// A test's window that saves after its folder was removed makes nothing again.
    #[test]
    fn a_save_after_the_folder_went_makes_nothing() {
        let dir = TempDir::new("session-gone");
        let root = dir.0.join("test");
        let file = SessionFile::new(&crate::home::Home::at(root.join("data/rosier.db")));
        file.give("fade 1\n".into(), false);
        file.write();
        assert!(!root.exists());
    }

    /// Where another rosier left the window of its board stays when this one, which has no board,
    /// saves something else.
    #[test]
    fn the_board_of_another_stays() {
        let dir = TempDir::new("session-board");
        let path = dir.0.join("session");
        let [one, other] = [(); 2].map(|()| SessionFile::new(&crate::home::Home::at(path.with_file_name("rosier.db"))));
        let was = "fade 1\nboard 0 0 300 200\n";
        std::fs::write(&path, was).unwrap();
        [&one, &other].iter().for_each(|file| file.was(was.into()));
        one.give("fade 1\nboard 50 60 300 200\n".into(), false);
        one.write();
        other.give("fade 0\nboard 0 0 300 200\n".into(), false);
        other.write();
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(now.contains("fade 0\n") && now.contains("board 50 60 300 200\n") && now.lines().count() == 2, "{now}");
    }
}
