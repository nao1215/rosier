//! A page of a book in a file of its own, for libmpv, which reads files, and
//! the script of picture in picture, for KWin.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// What the names of all these files start with.
const PREFIX: &str = "rosier-page-";

/// Longer than any page takes to read. A file older than this was left behind.
const LEFT_AFTER: Duration = Duration::from_secs(60 * 60);

/// The path of the file, which is deleted when this is dropped.
pub struct LoosePage(PathBuf);

impl LoosePage {
    /// Writes `data` to a new file with the extension `ext`, which libmpv and
    /// its helpers go by. Only the user can read or write it.
    pub fn new(data: &[u8], ext: &str) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("{}{}.{ext}", ours(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = folder().join(name);
        let mut new = std::fs::OpenOptions::new();
        // Never through a file or a link someone else put there.
        new.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        let mut file = match new.open(&path) {
            // Left by a rosier that was killed and had this process's number.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                std::fs::remove_file(&path)?;
                new.open(&path)?
            }
            file => file?,
        };
        let page = Self(path);
        file.write_all(data)?;
        Ok(page)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for LoosePage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What the names of this process's pages start with.
fn ours() -> String {
    format!("{PREFIX}{}-", std::process::id())
}

/// Deletes the pages this process is still reading, as it quits. Quitting does
/// not wait for the threads that would delete them.
pub fn forget_ours() {
    let ours = ours();
    forget_in(&folder(), |name, _| name.starts_with(&ours));
}

/// Deletes the pages a rosier that crashed or was killed left behind.
pub fn forget_left() {
    forget_in(&folder(), |_, age| age > LEFT_AFTER);
}

/// Whether `name` is one that `LoosePage::new` gives. Another program may have files of its own
/// there with a name that starts alike.
fn is_page(name: &str) -> bool {
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let numbers = name.strip_prefix(PREFIX).and_then(|rest| rest.split_once('.')?.0.split_once('-'));
    numbers.is_some_and(|(process, n)| number(process) && number(n))
}

/// Deletes the pages in `folder` that `gone` picks by name and age.
fn forget_in(folder: &Path, gone: impl Fn(&str, Duration) -> bool) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name();
        let Some(name) = name.to_str().filter(|n| is_page(n)) else { continue };
        let age = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        if gone(name, age) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// The folder the pages go to. It is the user's runtime folder where there is
/// one, which Linux keeps in memory, so the page is not written to the disk.
/// Else it is the temporary folder.
fn folder() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_dir());
    runtime.unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_there_while_it_is_held() {
        let (a, b) = (LoosePage::new(b"one", "avif").unwrap(), LoosePage::new(b"two", "jxl").unwrap());
        assert_ne!(a.path(), b.path());
        assert_eq!(std::fs::read(a.path()).unwrap(), b"one");
        assert_eq!(b.path().extension().unwrap(), "jxl");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(a.path()).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let path = a.path().to_path_buf();
        drop(a);
        assert!(!path.exists() && b.path().exists());
    }

    /// A page on disk when rosier quits, or left by one that was killed, is
    /// deleted, as it may be a page of a book read in private.
    #[test]
    fn pages_left_behind_are_deleted_and_no_other_file() {
        let dir = crate::test_dir::TempDir::new("loose-left");
        let old = std::time::SystemTime::now() - 2 * LEFT_AFTER;
        for (name, age) in [("rosier-page-1-0.avif", old), ("rosier-other.avif", old), ("rosier-page-notes.txt", old)] {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_modified(age).unwrap();
        }
        std::fs::write(dir.join("rosier-page-1-1.avif"), b"being read").unwrap();
        let left = || {
            let names = std::fs::read_dir(&*dir).unwrap().flatten().map(|f| f.file_name().into_string().unwrap());
            names.collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>()
        };
        forget_in(&dir, |_, age| age > LEFT_AFTER);
        assert_eq!(left(), ["rosier-other.avif", "rosier-page-1-1.avif", "rosier-page-notes.txt"]);
        forget_in(&dir, |name, _| name.starts_with("rosier-page-1-"));
        assert_eq!(left(), ["rosier-other.avif", "rosier-page-notes.txt"]);
    }
}
