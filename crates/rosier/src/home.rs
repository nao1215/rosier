//! Where rosier keeps what it writes: the library database and the small files
//! beside it. Every name is made here, so the list of what rosier leaves on the
//! disk is in one place (see `Home::all`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The database of one library, and so the folder of its small files.
/// Cheap to clone, for the threads that read and write them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home(Arc<Path>);

/// The small files to take along when the library moves to another folder.
/// A library moved without its lock opened unlocked.
pub const MOVED: [&str; 4] = [SESSION, LANG, LOCK, LOCK_PICTURE];

const SESSION: &str = "session";
const LANG: &str = "lang";
const LOCK: &str = "lock";
const LOCK_PICTURE: &str = "lockscreen.jpg";

impl Home {
    /// The library whose database is `db`.
    pub fn at(db: impl Into<PathBuf>) -> Self {
        Self(Arc::from(db.into()))
    }

    /// The library database.
    pub fn db(&self) -> &Path {
        &self.0
    }

    fn beside(&self, name: &str) -> PathBuf {
        self.0.with_file_name(name)
    }

    /// The panes, tabs and window as the last run left them.
    pub fn session(&self) -> PathBuf {
        self.beside(SESSION)
    }

    /// Held while the session is read or written, for one rosier at a time.
    pub fn session_lock(&self) -> PathBuf {
        self.beside("session.lock")
    }

    /// The display language the user chose. None there follows the system.
    pub fn lang(&self) -> PathBuf {
        self.beside(LANG)
    }

    /// The lock's password, hashed.
    pub fn lock(&self) -> PathBuf {
        self.beside(LOCK)
    }

    /// The user's own picture for the lock screen.
    pub fn lock_picture(&self) -> PathBuf {
        self.beside(LOCK_PICTURE)
    }

    /// Where the lock screen picture was taken from.
    pub fn lock_picture_from(&self) -> PathBuf {
        self.beside("lockscreen.from")
    }

    /// Held while the lock screen picture changes.
    pub fn lock_picture_lock(&self) -> PathBuf {
        self.beside("lockscreen.lock")
    }

    /// The folder of the boards' pictures. One database may go by several
    /// names (`ROSIER_DB` may be a name in the current folder), so it is found
    /// by the real folder.
    pub fn boards(&self) -> Option<PathBuf> {
        let db = std::path::absolute(&self.0).unwrap_or_else(|_| self.0.to_path_buf());
        db.parent().map(|dir| rosier_media::media::canonical_or_original(dir).join("boards"))
    }

    /// Held by the one rosier that has the boards.
    pub fn boards_lock(&self) -> PathBuf {
        self.beside("boards.lock")
    }

    /// Held by the rosier that has the library, so a second one only looks.
    pub fn db_lock(&self) -> PathBuf {
        self.with_end(".lock")
    }

    fn with_end(&self, end: &str) -> PathBuf {
        let mut p = self.0.as_os_str().to_owned();
        p.push(end);
        PathBuf::from(p)
    }

    #[cfg(test)]
    /// Everything rosier may write beside the database, the database itself
    /// and SQLite's files of it included. The folder of the boards holds files
    /// of any name.
    pub fn all(&self) -> Vec<PathBuf> {
        let sqlite = ["-wal", "-shm", "-journal"].map(|end| self.with_end(end));
        let mut all = vec![self.0.to_path_buf(), self.db_lock()];
        all.extend(sqlite);
        all.extend([self.session(), self.session_lock(), self.lang(), self.lock()]);
        all.extend([self.lock_picture(), self.lock_picture_from(), self.lock_picture_lock()]);
        all.push(self.boards_lock());
        all.extend(self.boards());
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_small_files_are_beside_the_database() {
        let home = Home::at("/data/rosier/rosier.db");
        assert_eq!(home.db(), Path::new("/data/rosier/rosier.db"));
        assert_eq!(home.session(), Path::new("/data/rosier/session"));
        assert_eq!(home.lang(), Path::new("/data/rosier/lang"));
        assert_eq!(home.lock(), Path::new("/data/rosier/lock"));
        assert_eq!(home.lock_picture(), Path::new("/data/rosier/lockscreen.jpg"));
        assert!(home.all().contains(&PathBuf::from("/data/rosier/rosier.db-wal")));
        assert!(home.all().contains(&PathBuf::from("/data/rosier/rosier.db.lock")));
    }

    #[test]
    fn what_moves_with_the_library_is_in_the_list() {
        let home = Home::at("/data/rosier/rosier.db");
        for name in MOVED {
            assert!(home.all().contains(&home.beside(name)), "{name}");
        }
    }
}
