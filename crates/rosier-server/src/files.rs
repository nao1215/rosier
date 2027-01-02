//! Open only relative to the directory approved by the operator. Only a
//! successful server scan supplies the identities to compare on later opens.
use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Root {
    path: Vec<u8>,
    device: u64,
    inode: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    device: u64,
    inode: u64,
    changed: (i64, i64),
    pub size: u64,
    pub modified: (i64, i64),
}

pub type Index = HashMap<PathBuf, Identity>;

#[cfg(unix)]
fn identity(meta: &Metadata) -> Option<Identity> {
    use std::os::unix::fs::MetadataExt as _;
    if meta.is_file() && meta.nlink() != 1 {
        return None;
    }
    Some(Identity {
        device: meta.dev(),
        inode: meta.ino(),
        changed: (meta.ctime(), meta.ctime_nsec()),
        size: meta.len(),
        modified: (meta.mtime(), meta.mtime_nsec()),
    })
}

// Until a directory-relative adapter is available, keep local scans usable
// and never authorize a remote file on platforms without this implementation.
#[cfg(not(unix))]
fn identity(_: &Metadata) -> Option<Identity> {
    None
}

impl Root {
    pub fn approve(path: &Path) -> Result<Self> {
        let meta = path.symlink_metadata()?;
        ensure!(meta.is_dir() && path.canonicalize()? == path, "check source root");
        let id = identity(&meta);
        Ok(Self {
            path: path.as_os_str().as_encoded_bytes().to_vec(),
            device: id.map_or(0, |v| v.device),
            inode: id.map_or(0, |v| v.inode),
        })
    }

    pub fn matches(&self, path: &Path) -> bool {
        Self::approve(path).is_ok_and(|current| current == *self)
    }

    pub fn open(&self, path: &Path) -> Option<Directory> {
        if !self.matches(path) {
            return None;
        }
        let file = File::open(path).ok()?;
        let id = identity(&file.metadata().ok()?)?;
        (id.device == self.device && id.inode == self.inode).then(|| Directory { path: path.to_owned(), file })
    }
}

pub struct Directory {
    path: PathBuf,
    file: File,
}

impl Directory {
    pub fn inspect(&self, path: &Path) -> Option<Identity> {
        let relative = path.strip_prefix(&self.path).ok()?;
        if !relative.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return None;
        }
        let file = beneath(&self.file, relative)?;
        let meta = file.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        identity(&meta)
    }
}

#[cfg(target_os = "linux")]
fn beneath(dir: &File, path: &Path) -> Option<File> {
    use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
    // O_PATH lets us check the opened object without reading a byte or
    // blocking on a FIFO. No symlinks, magic links or bind mounts.
    openat2(
        dir,
        path,
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )
    .ok()
    .map(File::from)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn beneath(dir: &File, path: &Path) -> Option<File> {
    use rustix::fs::{Mode, OFlags, openat};
    use std::os::unix::fs::MetadataExt as _;
    let device = dir.metadata().ok()?.dev();
    let mut parent = dir.try_clone().ok()?;
    for part in path.components() {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        parent = File::from(openat(&parent, part.as_os_str(), flags, Mode::empty()).ok()?);
        if parent.metadata().ok()?.dev() != device {
            return None;
        }
    }
    Some(parent)
}

#[cfg(not(unix))]
fn beneath(_: &File, _: &Path) -> Option<File> {
    None
}
