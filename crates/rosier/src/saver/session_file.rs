//! The session file, which is written off the UI thread.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::session;

/// What is to be in the session file. Only the last one given is written.
#[derive(Default)]
pub(crate) struct SessionFile {
    path: PathBuf,
    next: Mutex<Option<String>>,
    /// The session as last written. Whoever writes holds it, so one write follows the other.
    written: Mutex<String>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SessionFile {
    pub(super) fn new(path: PathBuf) -> Self {
        Self { path, ..Self::default() }
    }

    /// The file was read as `text`.
    pub(super) fn was(&self, text: String) {
        *lock(&self.written) = text;
    }

    pub(super) fn give(&self, text: String) {
        *lock(&self.next) = Some(text);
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
        let Some(text) = lock(&self.next).take().filter(|text| *text != *written) else { return };
        match self.write_over(&text, &written) {
            Ok(()) => *written = text,
            Err(e) => {
                log::warn!("writing {}: {e}", self.path.display());
                lock(&self.next).get_or_insert(text);
            }
        }
    }

    fn write_over(&self, text: &str, before: &str) -> std::io::Result<()> {
        let there = match std::fs::read_to_string(&self.path) {
            Ok(there) => there,
            // One that is not text is damaged. The start went on without it, and it is written anew.
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData) => {
                String::new()
            }
            // Written now, what another rosier has in it would be lost. It is tried again.
            Err(e) => return Err(e),
        };
        session::write(&self.path, &session::with_changes_of_others(text, before, &there))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rosier_media::test_dir::TempDir;

    #[test]
    fn the_last_one_given_is_written_also_when_it_takes_the_one_before_back() {
        let dir = TempDir::new("session-file");
        let file = SessionFile::new(dir.0.join("session"));
        let there = || std::fs::read_to_string(dir.0.join("session")).unwrap_or_default();
        for text in ["split 1\n", "split 2\n", "split 1\n"] {
            file.give(text.into());
            file.write();
            assert_eq!(there(), text);
        }
        file.give("split 4\n".into());
        file.give("split 1\n".into());
        file.write();
        assert_eq!((there().as_str(), file.owes()), ("split 1\n", false));
    }

    #[test]
    fn one_that_cannot_be_written_is_tried_again() {
        let dir = TempDir::new("session-later");
        let path = dir.0.join("session");
        std::fs::create_dir(&path).unwrap();
        let file = SessionFile::new(path.clone());
        file.give("split 2\n".into());
        file.write();
        assert!(file.owes());
        std::fs::remove_dir(&path).unwrap();
        file.write();
        assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), file.owes()), ("split 2\n", false));
    }

    /// Where another rosier left the window of its board stays when this one, which has no board,
    /// saves something else.
    #[test]
    fn the_board_of_another_stays() {
        let dir = TempDir::new("session-board");
        let path = dir.0.join("session");
        let [one, other] = [(); 2].map(|()| SessionFile::new(path.clone()));
        let was = "fade 1\nboard 0 0 300 200\n";
        std::fs::write(&path, was).unwrap();
        [&one, &other].iter().for_each(|file| file.was(was.into()));
        one.give("fade 1\nboard 50 60 300 200\n".into());
        one.write();
        other.give("fade 0\nboard 0 0 300 200\n".into());
        other.write();
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(now.contains("fade 0\n") && now.contains("board 50 60 300 200\n") && now.lines().count() == 2, "{now}");
    }
}
