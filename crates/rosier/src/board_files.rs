//! The files kept for the boards, each in the folder of its board.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use rosier_media::media;

/// What is to be written.
pub enum What<'a> {
    File(&'a Path, u64),
    Bytes(&'a [u8]),
}

impl What<'_> {
    fn len(&self) -> u64 {
        match self {
            What::File(_, len) => *len,
            What::Bytes(b) => b.len() as u64,
        }
    }

    fn open(&self) -> std::io::Result<Box<dyn std::io::Read + '_>> {
        Ok(match self {
            What::File(path, _) => Box::new(std::io::BufReader::new(std::fs::File::open(path)?)),
            What::Bytes(b) => Box::new(*b),
        })
    }

    /// Whether the file at `path` has the same in it.
    fn is_in(&self, path: &Path) -> bool {
        let same_long = std::fs::metadata(path).is_ok_and(|md| md.is_file() && md.len() == self.len());
        same_long && self.open().and_then(|a| Ok(same(a, std::fs::File::open(path)?))).unwrap_or(false)
    }
}

fn same(mut a: impl std::io::Read, mut b: impl std::io::Read) -> bool {
    use std::io::Read as _;
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let Ok(n) = a.by_ref().take(1 << 16).read(&mut x) else { return false };
        if n == 0 {
            return b.read(&mut y).is_ok_and(|n| n == 0);
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// The file of the folder `dir` that has the same in it as `what`.
fn there_already(dir: &Path, what: &What) -> std::io::Result<Option<PathBuf>> {
    let mut there = std::fs::read_dir(dir)?.filter_map(|e| Some(e.ok()?.path()));
    Ok(there.find(|p| media::kind_of(p).is_some() && what.is_in(p)))
}

/// A name in `dir` for what is not all there yet. Nobody else has it.
fn part_in(dir: &Path) -> PathBuf {
    static PARTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parts = std::iter::repeat_with(|| PARTS.fetch_add(1, Ordering::Relaxed));
    let mut parts = parts.map(|n| dir.join(format!(".rosier-{}-{n}.part", std::process::id())));
    parts.find(|p| !p.exists()).unwrap_or_default()
}

/// Whether `name` is one that `part_in` gave, and in which process.
fn part_of(name: &str) -> Option<u32> {
    let (process, n) = name.strip_prefix(".rosier-")?.strip_suffix(".part")?.split_once('-')?;
    n.parse::<u64>().ok().and(process.parse().ok())
}

/// `name`, and names like it for when that is taken.
fn names(name: &str) -> impl Iterator<Item = String> + use<> {
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = path.extension().map_or_default(|e| format!(".{}", e.to_string_lossy()));
    std::iter::once(name.to_owned()).chain((2..).map(move |n| format!("{stem} ({n}){ext}")))
}

/// For two of the same not to miss each other. It is not held for as long as a copy takes.
static NAMING: Mutex<()> = Mutex::new(());

/// Writes `what` to the new file `to`.
fn write_new(to: &Path, what: &What) -> std::io::Result<()> {
    let mut file = std::fs::File::create_new(to)?;
    // One that is being written over, or still comes in, is not all there.
    if std::io::copy(&mut what.open()?, &mut file)? != what.len() {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    file.flush()?;
    file.sync_all()
}

/// Puts `what` into the folder `dir` as `name`, or under a name like it where another file
/// has that. What is there already is not put there again. It has its name once all of it
/// is written, and no file that is there is written over.
pub fn keep_in(dir: &Path, name: &str, what: &What) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    if let Some(path) = there_already(dir, what)? {
        return Ok(path);
    }
    let part = part_in(dir);
    let kept = (|| {
        write_new(&part, what)?;
        let _naming = NAMING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(path) = there_already(dir, what)? {
            std::fs::remove_file(&part)?;
            return Ok(path);
        }
        for to in names(name).map(|n| dir.join(n)) {
            // Taking the name first keeps a file that came there meanwhile.
            match std::fs::File::create_new(&to) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
                Ok(_) => {
                    let moved = std::fs::rename(&part, &to);
                    if moved.is_err() {
                        let _ = std::fs::remove_file(&to);
                    }
                    return moved.map(|()| to);
                }
            }
        }
        unreachable!("one of the names is free")
    })();
    if kept.is_err() {
        // Ours, and not whole.
        let _ = std::fs::remove_file(&part);
    }
    kept
}

/// Puts the book of several files that `first` begins into a folder of its own in `dir`.
/// They find each other by their names, which stay. Returns its first file there.
pub fn keep_set(dir: &Path, first: &Path, later: &[PathBuf]) -> std::io::Result<PathBuf> {
    let files: Vec<&Path> = std::iter::once(first).chain(later.iter().map(PathBuf::as_path)).collect();
    let in_folder = |folder: &Path, file: &Path| folder.join(file.file_name().unwrap_or_default());
    let len = |file: &Path| std::fs::metadata(file).map(|md| md.len());
    let has_all =
        |folder: &Path| files.iter().all(|f| len(f).is_ok_and(|len| What::File(f, len).is_in(&in_folder(folder, f))));
    // Not one that is still written.
    let whole = |p: &PathBuf| {
        let half = p.file_name().and_then(|n| part_of(n.to_str()?)).is_some();
        !half && p.is_dir() && has_all(p)
    };
    let there =
        || -> std::io::Result<_> { Ok(std::fs::read_dir(dir)?.filter_map(|e| Some(e.ok()?.path())).find(whole)) };
    std::fs::create_dir_all(dir)?;
    if let Some(folder) = there()? {
        return Ok(in_folder(&folder, first));
    }
    let part = part_in(dir);
    let kept = (|| {
        std::fs::create_dir(&part)?;
        files.iter().try_for_each(|f| write_new(&in_folder(&part, f), &What::File(f, len(f)?)))?;
        let _naming = NAMING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(folder) = there()? {
            std::fs::remove_dir_all(&part)?;
            return Ok(in_folder(&folder, first));
        }
        let stem = first.file_stem().unwrap_or_default().to_string_lossy();
        // Without what looks like an extension, which the numbers would go before.
        let to = names(&stem.replace('.', " ")).map(|n| dir.join(n)).find(|p| !p.exists()).unwrap_or_default();
        std::fs::rename(&part, &to).map(|()| in_folder(&to, first))
    })();
    if kept.is_err() {
        // Ours, and not whole.
        let _ = std::fs::remove_dir_all(&part);
    }
    kept
}

/// Removes what a copy left half written when rosier was ended during it. This rosier alone
/// has the boards, and what another process began for `dir` is over.
pub fn tidy_folder(dir: &Path) {
    for path in std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())) {
        let of = path.file_name().and_then(|n| part_of(n.to_str()?));
        if of.is_some_and(|process| process != std::process::id()) {
            let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        }
    }
}
