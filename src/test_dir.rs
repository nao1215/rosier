//! A folder for one test.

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
