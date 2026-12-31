//! The session file, which is written off the UI thread.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::session;

/// How long a write waits for another rosier to finish its own, before it is tried again later.
const WAIT_FOR_OTHER: Duration = Duration::from_secs(2);

/// What is to be in the session file. Only the last one given is written.
#[derive(Default)]
pub(crate) struct SessionFile {
    path: PathBuf,
    next: Mutex<Option<String>>,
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
        // Another rosier that read the file before this one writes it would write over what this
        // one puts there. The lock is a file of its own, as the session is replaced.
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
        session::write(&self.path, &session::with_changes_of_others(text, before, &there))
    }

    /// Holds the lock beside the session until what is returned is dropped.
    fn hold(&self) -> std::io::Result<std::fs::File> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut open = std::fs::File::options();
        open.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let file = open.open(self.path.with_file_name("session.lock"))?;
        let until = Instant::now() + WAIT_FOR_OTHER;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "another rosier writes it"));
                }
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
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

    /// Two rosiers read the file before either writes it. Each has a setting of its own changed,
    /// and both are kept.
    #[test]
    fn two_that_read_before_either_writes_keep_both_changes() {
        let dir = TempDir::new("session-both");
        let path = dir.0.join("session");
        let was = "fade 1\nwheel zoom\n";
        std::fs::write(&path, was).unwrap();
        let [one, other] = [(); 2].map(|()| std::sync::Arc::new(SessionFile::new(path.clone())));
        [&one, &other].iter().for_each(|file| file.was(was.into()));
        let (read, wait) = std::sync::mpsc::channel();
        let (go, gone) = std::sync::mpsc::channel::<()>();
        *lock(&one.after_read) = Some(Box::new(move || {
            read.send(()).unwrap();
            gone.recv().unwrap();
        }));
        one.give("fade 0\nwheel zoom\n".into());
        let first = std::thread::spawn({
            let one = one.clone();
            move || one.write()
        });
        wait.recv().unwrap();
        other.give("fade 1\nwheel pages\n".into());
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
