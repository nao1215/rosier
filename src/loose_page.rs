//! A page of a book in a file of its own, for libmpv, which reads files.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The file, gone once it is dropped.
pub struct LoosePage(PathBuf);

impl LoosePage {
    /// Writes `data` with the extension `ext`, which libmpv and its helpers
    /// go by. Only the user can read it.
    pub fn new(data: &[u8], ext: &str) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("rosier-page-{}-{}.{ext}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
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

/// The user's runtime folder where there is one, which Linux keeps in memory,
/// so the page is not written to the disk. Else the temporary folder.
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
}
