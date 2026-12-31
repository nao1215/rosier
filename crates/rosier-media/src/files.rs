//! Writing files so that no half-written one is ever in their place.

use std::io::Write as _;
use std::path::Path;

/// Writes `data` to the file at `path`, whole or not at all. It is written
/// beside it first, then moved over it. `private` keeps it readable by this
/// user alone.
/// Holds the lock file at `path` for one process at a time until what is returned is dropped,
/// waiting `wait` at most for another that holds it. A file system that has no locks gives
/// None, and the work goes on without one.
pub fn hold(path: &Path, wait: std::time::Duration) -> std::io::Result<Option<std::fs::File>> {
    use std::fs::TryLockError;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut open = std::fs::File::options();
    open.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let file = open.open(path)?;
    let until = std::time::Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "another process holds it"));
            }
            Err(TryLockError::Error(e)) if e.kind() == std::io::ErrorKind::Unsupported => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
}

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

/// Does `f` with each of `items`, `threads` at a time, on threads of its own.
///
/// Those of rayon also sort and stack the grid for the window, which waited for a drive that
/// does not answer.
pub fn side_by_side<T: Send>(items: Vec<T>, threads: usize, f: impl Fn(T) + Sync) {
    let threads = threads.clamp(1, items.len().max(1));
    let queue = std::sync::Mutex::new(items.into_iter());
    let next = || queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(item) = next() {
                    f(item);
                }
            });
        }
    });
}

/// `side_by_side` for what `f` gives, in the order of `items`.
pub fn map_side_by_side<T: Send, R: Send>(items: Vec<T>, threads: usize, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    if items.len() < 2 {
        return items.into_iter().map(f).collect();
    }
    let made = std::sync::Mutex::new(items.iter().map(|_| None).collect::<Vec<_>>());
    side_by_side(items.into_iter().enumerate().collect(), threads, |(k, item)| {
        let one = f(item);
        made.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[k] = Some(one);
    });
    made.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner).into_iter().flatten().collect()
}

/// Whether the file at `path` is here by name alone, and opening it has OneDrive (or iCloud)
/// fetch it. Looking at that fetches nothing.
pub fn only_online(path: &Path) -> bool {
    let Ok(md) = std::fs::symlink_metadata(path) else { return false };
    #[cfg(windows)]
    {
        /// FILE_ATTRIBUTE_OFFLINE, _RECALL_ON_OPEN and _RECALL_ON_DATA_ACCESS.
        const FETCHED: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
        std::os::windows::fs::MetadataExt::file_attributes(&md) & FETCHED != 0
    }
    #[cfg(target_os = "macos")]
    {
        /// SF_DATALESS in <sys/stat.h>.
        const DATALESS: u32 = 0x4000_0000;
        std::os::macos::fs::MetadataExt::st_flags(&md) & DATALESS != 0
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = md;
        false
    }
}

/// The device the folder `dir` is on. None when it is not there.
///
/// A drive taken out of a fixed mount point (/mnt/comics) leaves an empty
/// folder on the disk under it, which this tells apart. Elsewhere than Unix, a
/// folder that is there is on device 0.
pub fn device(dir: &Path) -> Option<u64> {
    let md = std::fs::metadata(dir).ok().filter(std::fs::Metadata::is_dir)?;
    #[cfg(unix)]
    return Some(std::os::unix::fs::MetadataExt::dev(&md));
    #[cfg(not(unix))]
    {
        let _ = md;
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_item_is_done_once_and_so_many_at_a_time() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let (now, most, done) = (AtomicUsize::new(0), AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
        side_by_side((0..40).collect(), 3, |k: usize| {
            most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(1));
            now.fetch_sub(1, SeqCst);
            done.lock().unwrap().push(k);
        });
        let mut done = done.into_inner().unwrap();
        done.sort_unstable();
        assert_eq!(done, (0..40).collect::<Vec<_>>());
        assert!((2..=3).contains(&most.into_inner()));
        side_by_side(Vec::<usize>::new(), 3, |_| panic!("nothing to do"));
    }

    /// A write that fails leaves the old file and nothing beside it.
    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let dir = crate::test_dir::TempDir::new("write");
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
    }
}
