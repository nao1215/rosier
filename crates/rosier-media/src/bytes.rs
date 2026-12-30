//! Bytes looked up by position, in memory or in a file read only where it is
//! looked at.
//!
//! A camera RAW of 30 MB says in its first few KB when it was taken and where
//! its preview is.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

/// Bytes that are looked up by position.
pub trait Bytes {
    /// The `N` bytes at `at`; None past the end.
    fn at<const N: usize>(&self, at: usize) -> Option<[u8; N]>;
}

impl Bytes for [u8] {
    fn at<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        self.get(at..at.checked_add(N)?)?.try_into().ok()
    }
}

impl<B: Bytes + ?Sized> Bytes for &B {
    fn at<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        (**self).at(at)
    }
}

/// How much of a file one read takes in. It is more than the directories of a
/// RAW file at once, and little for a drive to pass over.
const BLOCK: usize = 64 << 10;

/// A file, read a block at a time as its bytes are asked for.
pub(crate) struct Blocks {
    file: RefCell<File>,
    read: RefCell<HashMap<usize, Box<[u8]>>>,
}

impl Blocks {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        Ok(Self { file: RefCell::new(File::open(path)?), read: RefCell::default() })
    }

    /// The bytes of `range`, read without going through the blocks, which keep
    /// the small parts only. None when the file ends before `range` does.
    pub fn range(&self, range: Range<usize>) -> Option<Vec<u8>> {
        let mut file = self.file.borrow_mut();
        // Checked first: a broken file can name a range of gigabytes.
        if range.end as u64 > file.metadata().ok()?.len() {
            return None;
        }
        file.seek(SeekFrom::Start(range.start as u64)).ok()?;
        let mut out = vec![0; range.len()];
        file.read_exact(&mut out).ok()?;
        Some(out)
    }

    fn byte(&self, at: usize) -> Option<u8> {
        let mut read = self.read.borrow_mut();
        let k = at / BLOCK;
        if let std::collections::hash_map::Entry::Vacant(e) = read.entry(k) {
            let mut file = self.file.borrow_mut();
            file.seek(SeekFrom::Start((k * BLOCK) as u64)).ok()?;
            let mut block = Vec::new();
            file.by_ref().take(BLOCK as u64).read_to_end(&mut block).ok()?;
            e.insert(block.into());
        }
        read[&k].get(at % BLOCK).copied()
    }

    /// How many bytes were read into blocks.
    #[cfg(any(test, feature = "testing"))]
    pub fn read_in(&self) -> usize {
        self.read.borrow().values().map(|b| b.len()).sum()
    }
}

impl Bytes for Blocks {
    fn at<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        let mut out = [0; N];
        for (k, b) in out.iter_mut().enumerate() {
            *b = self.byte(at.checked_add(k)?)?;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file gives the same bytes as memory, across blocks and at the end,
    /// and reads only the blocks asked for.
    #[test]
    fn a_file_reads_as_memory_does() {
        let temp = crate::test_dir::TempDir::new("blocks");
        let path = temp.join("file");
        let data: Vec<u8> = (0..5 * BLOCK + 10).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let file = Blocks::open(&path).unwrap();
        for at in [0, 5, BLOCK - 2, 5 * BLOCK + 6, 5 * BLOCK + 7, 9 * BLOCK, usize::MAX - 1] {
            assert_eq!(file.at::<4>(at), data[..].at::<4>(at), "at {at}");
        }
        assert!(file.read_in() <= 3 * BLOCK, "{}", file.read_in());
        assert_eq!(file.range(BLOCK - 3..2 * BLOCK + 3).as_deref(), Some(&data[BLOCK - 3..2 * BLOCK + 3]));
        assert_eq!(file.range(0..data.len() + 1), None);
        assert_eq!(file.range(0..usize::MAX), None);
    }
}
