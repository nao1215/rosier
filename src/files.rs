//! Writing files so that no half-written one is ever in their place.

use std::io::Write as _;
use std::path::Path;

/// Writes `data` to the file at `path`, whole or not at all: beside it first,
/// then moved over it. `private` keeps it readable by this user alone.
pub fn write_whole(path: &Path, data: &[u8], private: bool) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // One of its own for each write: with the same name, one rosier (or
    // thread) moved the other's half-written file into place.
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}-{n}.tmp", std::process::id()));
    let write = || {
        let mut new = std::fs::File::options();
        new.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if private {
            std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        new.open(&tmp)?.write_all(data)
    };
    let moved = write().and_then(|()| std::fs::rename(&tmp, path));
    if moved.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A write that fails leaves the old file and nothing beside it.
    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("rosier-write-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("taken/by a folder")).unwrap();
        write_whole(&dir.join("a.jpg"), b"one", false).unwrap();
        write_whole(&dir.join("a.jpg"), b"two", true).unwrap();
        assert_eq!(std::fs::read(dir.join("a.jpg")).unwrap(), b"two");
        // A folder with something in it cannot be replaced by a file.
        assert!(write_whole(&dir.join("taken"), b"three", false).is_err());
        assert!(write_whole(&dir.join("no such folder/a.jpg"), b"four", false).is_err());
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["a.jpg", "taken"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
