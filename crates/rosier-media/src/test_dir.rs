//! A folder for one test, and files that are not there.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A new, empty folder, removed when dropped, so a test that fails leaves
/// nothing behind either.
pub struct TempDir(pub PathBuf);

impl TempDir {
    /// Makes the folder. `tag` is in its name, to tell whose it is while the
    /// test runs.
    pub fn new(tag: &str) -> Self {
        // Tests run in parallel, and one may need two.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("rosier-test-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        // Left by a run that was killed and had this process's number.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `path` in this repository, whichever crate is tested and wherever the tests are run.
pub fn from_root(path: impl AsRef<Path>) -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join(path)
}

pub fn entry(id: i64, path: &str, kind: crate::media::Kind, size: u64, mtime: u64) -> crate::media::Entry {
    crate::media::Entry { id, path: PathBuf::from(path), kind, size, mtime, mtime_ns: 0 }
}
