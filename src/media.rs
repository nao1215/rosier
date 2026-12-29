//! Media files, with which extensions are pictures, videos and books, finding
//! them under a folder, ordering paths naturally and showing them to the user.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub(crate) use crate::exts::{JPEG, ext_lower};

/// `path` in its canonical form when it exists, or as it is when that cannot be
/// had.
pub fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// A path as people write it, for showing.
///
/// On Windows, `canonicalize` gives the verbatim form (`\\?\C:\Photos`,
/// `\\?\UNC\server\share`), which rosier keeps as the path's identity but
/// nobody types or recognizes.
pub fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) { without_verbatim_prefix(&text) } else { text }
}

fn without_verbatim_prefix(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Video,
    /// A comic archive (ZIP, RAR, 7z or TAR), a picture EPUB or a PDF, shown as
    /// one tile and read as pages.
    Book,
}

/// A file of the library, as the index has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Row id in the index. 0 for files that are not indexed (bench tools), and
    /// negative for those only looked at (see `library::with_visit`).
    pub id: i64,
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    /// Last modified, in whole seconds since the epoch.
    pub mtime: u64,
    /// The rest of that time, in nanoseconds. 0 where the file system keeps
    /// whole seconds or the index has not read it yet.
    ///
    /// A book in several volumes has the sizes and times of all of them mixed
    /// in, so it only tells one state of the set from another.
    pub mtime_ns: u32,
}

/// The size and time that tell one content of a file from another.
#[derive(Debug, Clone, Copy)]
pub struct Version {
    pub size: u64,
    pub mtime: u64,
    pub mtime_ns: u32,
}

impl Version {
    /// Whether both are the same content.
    ///
    /// A file rewritten within the same second at the same size differs in
    /// `mtime_ns` alone. A 0 there is not known (an index from before rosier
    /// kept it), not a difference.
    pub fn same_as(self, other: Version) -> bool {
        self.size == other.size
            && self.mtime == other.mtime
            && (self.mtime_ns == other.mtime_ns || self.mtime_ns == 0 || other.mtime_ns == 0)
    }
}

impl Entry {
    /// Whether `self` and `other` are the same content of a file, by size
    /// and time.
    pub fn same_version(&self, other: &Entry) -> bool {
        self.version().same_as(other.version())
    }

    pub fn version(&self) -> Version {
        Version { size: self.size, mtime: self.mtime, mtime_ns: self.mtime_ns }
    }

    pub fn is_jpeg(&self) -> bool {
        ext_lower(&self.path).is_some_and(|e| JPEG.contains(&e.as_str()))
    }

    /// Whether libmpv decodes the picture (through FFmpeg), as it does AVIF,
    /// HEIC/HEIF and PFM. rosier links no decoder of its own for them, so no
    /// other library or license comes with them.
    pub fn decoded_by_mpv(&self) -> bool {
        self.kind == Kind::Image && ext_lower(&self.path).is_some_and(|e| MPV_IMAGES.contains(&e.as_str()))
    }
}

/// Pictures read through libmpv. PFM (Netpbm's floating-point kin) is among
/// them, as the image crate does not read it.
const MPV_IMAGES: [&str; 4] = ["avif", "heic", "heif", "pfm"];

/// Netpbm's pictures, which the image crate reads. It knows them by their first
/// bytes, P1 to P7.
pub(crate) const NETPBM: [&str; 5] = ["pbm", "pgm", "ppm", "pnm", "pam"];

/// The other pictures, which the image crate reads, or rosier itself with other
/// crates (SVG, PSD and JPEG XL among them).
const STILL: [&str; 22] = [
    "jxl", "png", "apng", "gif", "webp", "bmp", "tif", "tiff", "svg", "psd", "tga", "ico", "qoi", "dds", "exr", "hdr",
    "jp2", "j2k", "j2c", "jpc", "jpf", "jpx",
];

/// Books that are never plain archives.
const BOOK: [&str; 5] = ["cbz", "cbr", "cb7", "cbt", "epub"];

/// Archives rosier shows as books but does not offer to open from the file
/// manager, because they are far more often archives than books.
const ARCHIVE: [&str; 4] = ["zip", "rar", "7z", "tar"];

/// Video extensions. libmpv plays many more containers.
///
/// These are the ones found in photo and video folders, with phones (.3gp),
/// camcorders (.mts and .m2ts, AVCHD), DVD-era MPEG and Ogg Theora among them.
const VIDEO: [&str; 15] =
    ["mp4", "mkv", "avi", "mov", "webm", "m4v", "ts", "wmv", "flv", "m2ts", "mts", "mpg", "mpeg", "3gp", "ogv"];

/// The extensions rosier offers to open from the file manager ("Open with"
/// on Windows). They are every one it shows except `ARCHIVE`.
#[cfg(any(windows, test))]
pub(crate) fn open_with_extensions() -> Vec<&'static str> {
    let mut exts = JPEG.to_vec();
    exts.extend(STILL);
    exts.extend(BOOK);
    exts.push("pdf");
    exts.extend(crate::layered::LAYERED);
    exts.extend(MPV_IMAGES);
    exts.extend(NETPBM);
    exts.extend(crate::formats::RAW);
    exts.extend(VIDEO);
    exts
}

pub fn kind_of(path: &Path) -> Option<Kind> {
    match ext_lower(path)?.as_str() {
        e if JPEG.contains(&e)
            || STILL.contains(&e)
            || MPV_IMAGES.contains(&e)
            || NETPBM.contains(&e)
            || crate::layered::LAYERED.contains(&e) =>
        {
            Some(Kind::Image)
        }
        e if crate::formats::RAW.contains(&e) => Some(Kind::Image),
        e if BOOK.contains(&e) || ARCHIVE.contains(&e) || e == "pdf" => Some(Kind::Book),
        e if VIDEO.contains(&e) => Some(Kind::Video),
        _ => None,
    }
}

/// The library entry for the file at `path`, or None when rosier does not
/// show it. `metadata` is read only for a file rosier shows.
pub fn entry(path: PathBuf, metadata: impl FnOnce() -> Option<std::fs::Metadata>) -> Option<Entry> {
    let kind = kind_of(&path)?;
    // A Live Photo's MOV is shown as the motion of its still.
    if kind == Kind::Video && crate::motion::is_live_video(&path) {
        return None;
    }
    let md = metadata()?;
    let since = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    let (mtime, mtime_ns) = since.map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
    Some(Entry { id: 0, path, kind, size: md.len(), mtime, mtime_ns })
}

/// [`entry`] of the file at `path` as a scan of its folder has it, a RAR set as one book.
pub fn entry_in_folder(path: &Path) -> Option<Entry> {
    let mut e = entry(path.to_path_buf(), || std::fs::metadata(path).ok())?;
    if let Some(stamps) = crate::rarset::set_at(path) {
        count_volumes(&mut e, &stamps);
    }
    Some(e)
}

/// Puts the later volumes of a RAR set, as `stamps` has them, into the size and time of
/// its first, `e`.
///
/// A set's size and time are its volumes', so one copied in or changed later is a change
/// to the book. The sizes and times of all of them go into the time's nanoseconds too, so
/// a volume replaced by one of the same length and an older time is a change as well.
fn count_volumes(e: &mut Entry, stamps: &[crate::rarset::Stamp]) {
    use std::hash::{Hash, Hasher};
    for (_, md) in stamps {
        let Some((len, modified)) = md else { continue };
        e.size += len;
        if let Some(d) = modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            && (d.as_secs(), d.subsec_nanos()) > (e.mtime, e.mtime_ns)
        {
            (e.mtime, e.mtime_ns) = (d.as_secs(), d.subsec_nanos());
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    stamps.hash(&mut h);
    e.mtime_ns = ((u64::from(e.mtime_ns) ^ h.finish()) % 1_000_000_000) as u32;
}

/// What a walk of a folder found.
#[derive(Debug, Default)]
pub struct Scan {
    /// Every picture, video and book, sorted by path.
    pub entries: Vec<Entry>,
    /// Folders and files that could not be read (no permission, an I/O error).
    /// What is under them was not seen, which is not the same as gone, so the
    /// index leaves those items as they were.
    pub unreadable: Vec<PathBuf>,
    /// The folders below the scanned one where another drive is mounted
    /// (`Photos/NAS`) and has files. Known on Unix only.
    pub drives: Vec<PathBuf>,
}

impl Scan {
    /// Whether `path` lies under something this walk could not read.
    pub fn unseen(&self, path: &Path) -> bool {
        self.unreadable.iter().any(|u| path.starts_with(u))
    }
}

/// Walks `root` in parallel. A folder that is not there (a disk taken
/// out) gives nothing, so its items go missing until it is back.
pub fn scan(root: &Path) -> Scan {
    scan_skipping(root, &own_dirs())
}

/// rosier's own folders.
///
/// Its thumbnails are JPEGs, and on Windows they sit in the user's profile, so
/// a library that holds the profile would take them in as photos and make
/// thumbnails of them in turn.
pub fn own_dirs() -> Vec<PathBuf> {
    [crate::dirs::rosier_data(), crate::dirs::rosier_cache()].iter().map(|d| canonical_once_there(d)).collect()
}

/// The canonical form `path` has, or gets once it is made.
fn canonical_once_there(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) if !dir.as_os_str().is_empty() => canonical_once_there(dir).join(name),
        _ => path.to_path_buf(),
    })
}

/// [`own_dirs`] as the system said them a moment ago. A board asks for each of its pictures
/// every time it is drawn.
fn own_dirs_lately() -> Arc<Vec<PathBuf>> {
    type Lately = Option<(Instant, Arc<Vec<PathBuf>>)>;
    static LATELY: Mutex<Lately> = Mutex::new(None);
    let mut lately = LATELY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match &*lately {
        Some((at, own)) if at.elapsed() < Duration::from_secs(2) => own.clone(),
        _ => {
            let own = Arc::new(own_dirs());
            *lately = Some((Instant::now(), own.clone()));
            own
        }
    }
}

/// Whether `path` is a file with a name starting with ".", which scans leave out.
pub fn dot_name(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"."))
}

/// Whether `name` is that of a folder Windows keeps for itself at the top of each drive.
/// What was deleted stays in the first until it is emptied.
fn is_of_windows(name: &std::ffi::OsStr) -> bool {
    ["$Recycle.Bin", "System Volume Information"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// Whether the scan of `root` leaves `path` out, as a hidden folder or file (a
/// name starting with ".") or one of Windows' below the root, or as one of rosier's own
/// folders.
pub fn scan_leaves_out(root: &Path, path: &Path) -> bool {
    let left = |name: &std::ffi::OsStr| name.as_encoded_bytes().starts_with(b".") || is_of_windows(name);
    let hidden = path.strip_prefix(root).is_ok_and(|rel| rel.components().any(|c| left(c.as_os_str())));
    hidden || {
        let own = own_dirs_lately();
        in_own_dirs(path, &own) && !in_own_dirs(root, &own)
    }
}

/// Whether `path` lies in one of `own` (see [`own_dirs`]).
pub fn in_own_dirs(path: &Path, own: &[PathBuf]) -> bool {
    own.iter().any(|d| path.starts_with(d))
}

/// [`scan`], leaving out the folders in `skip` and what is under them. A root
/// inside one of them is still walked, because the user chose it.
pub fn scan_skipping(root: &Path, skip: &[PathBuf]) -> Scan {
    scan_with_metadata(root, skip, None, &|p| std::fs::metadata(p))
}

/// The files right in `dir`, without its subfolders, for a folder looked
/// at because a file in it was opened from outside the library.
pub fn scan_folder(dir: &Path) -> Scan {
    scan_with_metadata(dir, &[], Some(1), &|p| std::fs::metadata(p))
}

/// Where folders are walked, which is on threads of their own.
///
/// On rayon's global pool jwalk gives up when the pool has not started the walk
/// within a second (pictures decoding on every core, a 360 video being
/// projected). Its error of no path read as the whole folder unreadable, so the
/// library came out empty and new files were not taken in. Nothing on these
/// threads waits for a walk, so the walk need not be given up on.
fn walk_parallelism() -> jwalk::Parallelism {
    static POOL: std::sync::OnceLock<Option<std::sync::Arc<rayon::ThreadPool>>> = std::sync::OnceLock::new();
    let pool = POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .thread_name(|i| format!("rosier-walk-{i}"))
            .build()
            .ok()
            .map(std::sync::Arc::new)
    });
    match pool {
        Some(pool) => jwalk::Parallelism::RayonExistingPool { pool: pool.clone(), busy_timeout: None },
        None => jwalk::Parallelism::Serial,
    }
}

fn scan_with_metadata(
    root: &Path,
    skip: &[PathBuf],
    depth: Option<usize>,
    metadata: &(impl Fn(&PathBuf) -> std::io::Result<std::fs::Metadata> + Sync),
) -> Scan {
    use rayon::prelude::*;
    let mut files = Vec::new();
    let mut unreadable = Vec::new();
    match root.metadata() {
        Ok(md) if md.is_dir() => {}
        Ok(_) => return Scan::default(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Scan::default(),
        Err(_) => return Scan { unreadable: vec![root.to_path_buf()], ..Scan::default() },
    }
    let root_device = root.metadata().ok().and_then(|md| device(&md));
    let skip = skip.to_vec();
    let walk = jwalk::WalkDir::new(root).skip_hidden(true).parallelism(walk_parallelism());
    let walk = match depth {
        Some(d) => walk.max_depth(d),
        None => walk,
    };
    let walk = walk.process_read_dir(move |depth, _, _, children| {
        // No depth: the call that hands over the root itself, kept.
        if depth.is_none() {
            return;
        }
        let left = |e: &jwalk::DirEntry<((), ())>| is_of_windows(&e.file_name) || skip.contains(&e.path());
        children.retain(|c| c.as_ref().map_or(true, |e| !(e.file_type().is_dir() && left(e))));
    });
    for entry in walk {
        let e = match entry {
            Ok(e) => e,
            Err(err) => {
                unreadable.push(err.path().map_or_else(|| root.to_path_buf(), Path::to_path_buf));
                continue;
            }
        };
        // jwalk attaches a failed read_dir to the folder's own entry.
        if e.read_children.as_ref().is_some_and(|c| c.error().is_some()) {
            unreadable.push(e.path());
        }
        if e.file_type().is_file() && kind_of(Path::new(&e.file_name)).is_some() {
            files.push(e.path());
        }
    }
    // A RAR set's later volumes are read with its first, as one book.
    let sets = crate::rarset::sets_in(&files);
    let later: std::collections::HashSet<&Path> = sets.values().flatten().map(|s| s.0.as_path()).collect();
    files.retain(|p| !later.contains(p.as_path()));
    // jwalk reads folders in parallel but hands back one folder's files on
    // one thread, so a folder of 20,000 photos made 20,000 metadata reads in
    // a row (most of a first scan). They run on every core instead.
    let elsewhere = std::sync::Mutex::new(std::collections::HashMap::new());
    let read: Vec<Result<Entry, PathBuf>> = files
        .into_par_iter()
        .filter_map(|p| match metadata(&p) {
            Ok(md) => {
                if let Some(d) = device(&md).filter(|d| Some(*d) != root_device)
                    && let Some(dir) = p.parent()
                {
                    let mut dirs = elsewhere.lock().unwrap_or_else(|e| e.into_inner());
                    if !dirs.contains_key(dir) {
                        dirs.insert(dir.to_path_buf(), d);
                    }
                }
                entry(p, || Some(md)).map(Ok)
            }
            // Deleted since the folder was listed: gone, not unreadable.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => Some(Err(p)),
        })
        .collect();
    let mut entries = Vec::with_capacity(read.len());
    for r in read {
        match r {
            Ok(mut e) => {
                if let Some(stamps) = sets.get(&e.path) {
                    count_volumes(&mut e, stamps);
                }
                entries.push(e);
            }
            Err(p) => unreadable.push(p),
        }
    }
    entries.par_sort_by(|a, b| natural_cmp(&a.path, &b.path));
    let elsewhere = elsewhere.into_inner().unwrap_or_else(|e| e.into_inner());
    let drives = drives_below(root, elsewhere, &|dir| std::fs::metadata(dir).ok().and_then(|md| device(&md)));
    Scan { entries, unreadable, drives }
}

/// The device a file is on. None where that is not told (not Unix).
fn device(md: &std::fs::Metadata) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        Some(md.dev())
    }
    #[cfg(not(unix))]
    {
        let _ = md;
        None
    }
}

/// Where the drives are mounted that hold `dirs`, folders below `root` with the
/// device each is on. That is the topmost folder on the same device.
fn drives_below(
    root: &Path,
    dirs: std::collections::HashMap<PathBuf, u64>,
    device_of: &dyn Fn(&Path) -> Option<u64>,
) -> Vec<PathBuf> {
    let mut drives: Vec<PathBuf> = Vec::new();
    for (dir, device) in dirs {
        let mut top = dir.as_path();
        while let Some(up) = top.parent().filter(|p| *p != root && p.starts_with(root) && device_of(p) == Some(device))
        {
            top = up;
        }
        if top != root && !drives.iter().any(|d| d == top) {
            drives.push(top.to_path_buf());
        }
    }
    drives
}

/// Compares paths the way people count, with "clip_2" before "clip_10".
pub fn natural_cmp(a: &Path, b: &Path) -> std::cmp::Ordering {
    let (a, b) = (a.as_os_str().as_encoded_bytes(), b.as_os_str().as_encoded_bytes());
    let skip = natural_prefix(a, b);
    natural_bytes(&a[skip..], &b[skip..])
}

/// How many bytes at the start of `a` and `b` can be skipped as equal. They are
/// compared a word at a time, and a number is kept whole for the comparison.
fn natural_prefix(a: &[u8], b: &[u8]) -> usize {
    let mut n = 0;
    for (left, right) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        if left != right {
            break;
        }
        n += 8;
    }
    // Not in the middle of a full-width character.
    while n > 0 && (a[n - 1] == FULL_WIDTH || (n > 1 && a[n - 2] == FULL_WIDTH)) {
        n -= 1;
    }
    let digit_at = |s: &[u8]| n < s.len() && letter(s, n).0.is_ascii_digit();
    if digit_at(a) || digit_at(b) {
        loop {
            if n > 0 && a[n - 1].is_ascii_digit() {
                n -= 1;
            } else if n > 2 && a[n - 3] == FULL_WIDTH && letter(a, n - 3).0.is_ascii_digit() {
                n -= 3;
            } else {
                break;
            }
        }
    }
    n
}

#[cfg(test)]
std::thread_local! { pub(crate) static COMPARES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
std::thread_local! { static COMPARED_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The byte every full-width letter, digit and sign starts with in UTF-8.
const FULL_WIDTH: u8 = 0xEF;

/// The letter of `s` at `i` and how many bytes it takes. A full-width one ("１",
/// "Ａ") is given as its ASCII letter, anything else a byte at a time.
fn letter(s: &[u8], i: usize) -> (u8, usize) {
    match s[i..] {
        [FULL_WIDTH, 0xBC, c @ 0x81..=0xBF, ..] => (c - 0x60, 3),
        [FULL_WIDTH, 0xBD, c @ 0x80..=0x9E, ..] => (c - 0x20, 3),
        [0xE3, 0x80, 0x80, ..] => (b' ', 3),
        [c, ..] => (c, 1),
        [] => (0, 0),
    }
}

/// Where the letter of `s` at `i` sorts in `natural_cmp`, and its length.
///
/// Letters sort together in either case. A separator sorts before everything,
/// the same with `\` on Windows, so a folder's files come before those of a
/// folder whose name goes on past it ("Chapter 1/" before "Chapter 1.5/"). A
/// full-width slash is part of a name.
fn natural_rank(s: &[u8], i: usize) -> (u8, usize) {
    match letter(s, i) {
        (b'/', 1) => (0, 1),
        (b'\\', 1) if cfg!(windows) => (0, 1),
        (c, len) => (c.to_ascii_lowercase(), len),
    }
}

/// The digits of `s` from `i` on, half-width or full-width. Gives where the
/// ones after the leading zeros start, how many those are, how many there are
/// in all, and where they end.
fn digit_run(s: &[u8], mut i: usize) -> (usize, usize, usize, usize) {
    let (mut start, mut count, mut all) = (i, 0, 0);
    while i < s.len() {
        let (c, len) = letter(s, i);
        if !c.is_ascii_digit() {
            break;
        }
        i += len;
        all += 1;
        if count == 0 && c == b'0' {
            start = i;
        } else {
            count += 1;
        }
    }
    (start, count, all, i)
}

/// Which of two runs of `count` digits, from `i` in `a` and `j` in `b`, is
/// the larger number.
fn cmp_digits(a: &[u8], mut i: usize, b: &[u8], mut j: usize, count: usize) -> std::cmp::Ordering {
    for _ in 0..count {
        let ((x, dx), (y, dy)) = (letter(a, i), letter(b, j));
        if x != y {
            return x.cmp(&y);
        }
        i += dx;
        j += dy;
    }
    std::cmp::Ordering::Equal
}

fn natural_bytes(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    #[cfg(test)]
    COMPARES.set(COMPARES.get() + 1);
    #[cfg(test)]
    COMPARED_BYTES.set(a.len());
    use std::cmp::Ordering;
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        let (x, y) = (a[i], b[j]);
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let run = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (end_a, end_b) = (i + run(&a[i..]), j + run(&b[j..]));
            // A full-width digit may go on with either number.
            if a.get(end_a) != Some(&FULL_WIDTH) && b.get(end_b) != Some(&FULL_WIDTH) {
                // By value: drop leading zeros, then length, then digits.
                // Ties on value fall back to the shorter run.
                let (na, nb) = (&a[i..end_a], &b[j..end_b]);
                let ta = &na[na.iter().take_while(|&&c| c == b'0').count()..];
                let tb = &nb[nb.iter().take_while(|&&c| c == b'0').count()..];
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)).then_with(|| na.len().cmp(&nb.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
                (i, j) = (end_a, end_b);
                continue;
            }
        } else if x == y && x < 0x80 {
            i += 1;
            j += 1;
            continue;
        }
        let ((ca, la), (cb, lb)) = (natural_rank(a, i), natural_rank(b, j));
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            // As above, in either width.
            let (si, na, all_a, end_a) = digit_run(a, i);
            let (sj, nb, all_b, end_b) = digit_run(b, j);
            let ord = na.cmp(&nb).then_with(|| cmp_digits(a, si, b, sj, na)).then_with(|| all_a.cmp(&all_b));
            if ord != Ordering::Equal {
                return ord;
            }
            (i, j) = (end_a, end_b);
        } else if ca != cb {
            return ca.cmp(&cb);
        } else {
            i += la;
            j += lb;
        }
    }
    // One name goes on past the other, or they differ only in case or width.
    (i < a.len()).cmp(&(j < b.len())).then_with(|| a.cmp(b))
}

/// How large a file was at some time, and a hash of its last bytes then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tail {
    pub size: u64,
    hash: u64,
}

/// The tail of the first `size` bytes of the file at `path`. None when it has
/// fewer.
///
/// A file that grew has the one it had before. Another file written over it
/// does not.
pub fn tail(path: &Path, size: u64) -> Option<Tail> {
    use std::hash::{Hash, Hasher};
    use std::io::{Read, Seek};
    let mut file = std::fs::File::open(path).ok()?;
    let mut end = vec![0; size.min(64 << 10) as usize];
    file.seek(std::io::SeekFrom::Start(size - end.len() as u64)).ok()?;
    file.read_exact(&mut end).ok()?;
    let mut hash = std::hash::DefaultHasher::new();
    end.hash(&mut hash);
    Some(Tail { size, hash: hash.finish() })
}

#[cfg(test)]
mod tests {
    /// A file is the same version while its size and time are. A part of a
    /// second that was never read is no difference.
    /// A drive of Windows has what was deleted in a folder at its top.
    #[test]
    fn what_is_in_the_recycle_bin_is_not_in_the_library() {
        let d = crate::test_dir::TempDir::new("recycle");
        for path in
            ["$Recycle.Bin/S-1-5-21/$R1.jpg", "$RECYCLE.BIN/$R2.jpg", "System Volume Information/a.jpg", "a/b.jpg"]
        {
            std::fs::create_dir_all(d.join(path).parent().unwrap()).unwrap();
            std::fs::write(d.join(path), b"x").unwrap();
        }
        let found: Vec<_> = super::scan(&d.0).entries.into_iter().map(|e| e.path).collect();
        assert_eq!(found, [d.join("a/b.jpg")]);
        assert!(
            super::scan_leaves_out(&d.0, &d.join("$RECYCLE.BIN/$R2.jpg")) && !super::scan_leaves_out(&d.0, &found[0])
        );
    }

    #[test]
    fn a_version_is_a_size_and_a_time() {
        let e = |size, mtime, mtime_ns| super::Entry {
            id: 1,
            path: "a.jpg".into(),
            kind: super::Kind::Image,
            size,
            mtime,
            mtime_ns,
        };
        assert!(e(5, 7, 3).same_version(&e(5, 7, 3)));
        assert!(e(5, 7, 0).same_version(&e(5, 7, 3)) && e(5, 7, 3).same_version(&e(5, 7, 0)));
        assert!(!e(5, 7, 3).same_version(&e(5, 7, 4)));
        assert!(!e(5, 7, 0).same_version(&e(5, 8, 0)));
        assert!(!e(5, 7, 0).same_version(&e(6, 7, 0)));
    }

    #[test]
    fn a_scan_leaves_hidden_folders_and_rosiers_own_out() {
        let root = Path::new("/photos/.album");
        assert!(!super::scan_leaves_out(root, Path::new("/photos/.album/trip/1.jpg")), "the root itself was chosen");
        assert!(super::scan_leaves_out(root, Path::new("/photos/.album/.cache/1.jpg")));
        assert!(super::scan_leaves_out(root, Path::new("/photos/.album/trip/.1.jpg")));
        let own = super::own_dirs();
        assert_eq!(own.len(), 2);
        for dir in &own {
            assert!(dir.is_absolute());
            // From above, rosier's folder is left out. Chosen itself, it is
            // read. (On Windows the cache lies in the data folder.)
            let above = dir.ancestors().find(|d| !super::in_own_dirs(d, &own)).unwrap();
            assert!(super::scan_leaves_out(above, &dir.join("thumb.jpg")));
            assert!(!super::scan_leaves_out(dir, &dir.join("thumb.jpg")));
        }
    }

    /// A folder's files come before those of a folder whose name goes on past
    /// it ("Chapter 1/" before "Chapter 1.5/", "Trip/" before "Trip2/"), as a
    /// separator sorts before every other character, on every system.
    #[test]
    fn a_folder_comes_before_one_whose_name_goes_on_past_it() {
        use std::cmp::Ordering::Less;
        let cmp = |a: &str, b: &str| super::natural_cmp(Path::new(a), Path::new(b));
        assert_eq!(cmp("Chapter 1/01.jpg", "Chapter 1.5/01.jpg"), Less);
        assert_eq!(cmp("01/a.jpg", "01-02/a.jpg"), Less);
        assert_eq!(cmp("Vol1/a.jpg", "Vol1 (extra)/a.jpg"), Less);
        assert_eq!(cmp("Trip/z.jpg", "Trip2/a.jpg"), Less);
        if cfg!(windows) {
            assert_eq!(cmp("Trip\\z.jpg", "Trip2\\a.jpg"), Less);
        }
        // Numbers still count as numbers.
        assert_eq!(cmp("p2.jpg", "p10.jpg"), Less);
    }

    #[test]
    fn verbatim_prefix_is_not_shown() {
        use super::without_verbatim_prefix as w;
        assert_eq!(w(r"\\?\C:\Photos\2026"), r"C:\Photos\2026");
        assert_eq!(w(r"\\?\UNC\nas\share\Photos"), r"\\nas\share\Photos");
        assert_eq!(w(r"C:\Photos"), r"C:\Photos");
        assert_eq!(w("/home/me/Pictures"), "/home/me/Pictures");
    }

    /// Everything offered under "Open with" is something rosier shows, and
    /// .zip, .rar, .7z and .tar, mostly archives, are left out.
    #[test]
    fn open_with_offers_what_rosier_shows_but_plain_archives() {
        let exts = super::open_with_extensions();
        for e in &exts {
            assert!(super::kind_of(Path::new(&format!("a.{e}"))).is_some(), "{e}");
        }
        for e in ["zip", "rar", "7z", "tar"] {
            assert!(!exts.contains(&e), "{e}");
        }
        for e in ["jpg", "heic", "png", "cbz", "cbr", "cb7", "cbt", "pdf", "mp4", "mkv", "dng"] {
            assert!(exts.contains(&e), "{e}");
        }
        let mut sorted = exts.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), exts.len(), "no extension twice");
    }

    /// The Store package declares the same "Open with" types itself.
    #[test]
    fn the_store_package_opens_the_same_files() {
        let manifest = include_str!("../packaging/windows/AppxManifest.xml.in");
        let mut declared: Vec<String> =
            manifest.split("<uap:FileType>.").skip(1).map(|rest| rest.split('<').next().unwrap().to_string()).collect();
        let mut ours: Vec<String> = super::open_with_extensions().iter().map(|e| e.to_string()).collect();
        declared.sort();
        ours.sort();
        assert_eq!(declared, ours);
    }

    use super::natural_cmp;
    use std::cmp::Ordering::*;
    use std::path::Path;

    #[test]
    fn missing_path_keeps_its_original_spelling() {
        let temp = crate::test_dir::TempDir::new("missing-path");
        let path = temp.join("missing/../photo.jpg");
        assert!(!path.exists());
        assert_eq!(super::canonical_or_original(&path), path);
    }

    #[cfg(unix)]
    #[test]
    fn existing_symlink_resolves_to_its_target() {
        let temp = crate::test_dir::TempDir::new("path-symlink");
        let link = temp.join("link");
        let target = std::env::current_exe().unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(super::canonical_or_original(&link), target.canonicalize().unwrap());
    }

    #[test]
    fn unreadable_files_are_reported_and_deleted_ones_dropped() {
        let root = crate::test_dir::TempDir::new("metadata-error");
        for n in ["a.jpg", "b.jpg", "c.jpg"] {
            std::fs::write(root.join(n), b"x").unwrap();
        }
        let scan = super::scan_with_metadata(&root, &[], None, &|p| match p.file_name().unwrap().to_str().unwrap() {
            "a.jpg" => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied")),
            "b.jpg" => Err(std::io::Error::new(std::io::ErrorKind::NotFound, "deleted")),
            _ => std::fs::metadata(p),
        });
        let names: Vec<_> = scan.entries.iter().map(|e| e.path.file_name().unwrap().to_owned()).collect();
        assert_eq!(names, ["c.jpg"]);
        assert_eq!(scan.unreadable, [root.join("a.jpg")]);
        assert!(scan.unseen(&root.join("a.jpg")) && !scan.unseen(&root.join("b.jpg")));
        assert!(super::scan(&root.join("not-there")).entries.is_empty(), "a missing folder lists nothing");
    }

    /// A scan finds the files while pictures decode on every thread of rayon's
    /// global pool.
    ///
    /// Doing so for over a second made jwalk give up on the walk with an error
    /// of no path. The whole folder read as unreadable and the library came out
    /// empty.
    #[test]
    fn a_scan_finds_the_files_while_the_global_pool_is_busy() {
        let temp = crate::test_dir::TempDir::new("busy-pool");
        let root = super::canonical_or_original(&temp);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.jpg"), b"x").unwrap();
        std::fs::write(root.join("sub/b.png"), b"x").unwrap();
        let threads = rayon::current_num_threads();
        let started = std::sync::Arc::new(std::sync::Barrier::new(threads + 1));
        for _ in 0..threads {
            let started = started.clone();
            rayon::spawn(move || {
                started.wait();
                std::thread::sleep(std::time::Duration::from_millis(1500));
            });
        }
        // Every worker is now asleep.
        started.wait();
        let scan = super::scan_skipping(&root, &[]);
        let names: Vec<_> = scan.entries.iter().map(|e| e.path.clone()).collect();
        assert_eq!(names, [root.join("a.jpg"), root.join("sub/b.png")]);
        assert!(scan.unreadable.is_empty(), "{:?}", scan.unreadable);
    }

    #[test]
    fn rosiers_own_thumbnails_are_not_taken_in() {
        // The Windows layout: the cache inside the profile the user added.
        let temp = crate::test_dir::TempDir::new("own-dirs");
        let root = super::canonical_or_original(&temp);
        let cache = root.join("AppData/Local/rosier/cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("0f3a9c.jpg"), b"x").unwrap();
        std::fs::write(root.join("photo.jpg"), b"x").unwrap();
        let own = [root.join("AppData/Local/rosier")];
        let names: Vec<_> = super::scan_skipping(&root, &own).entries.iter().map(|e| e.path.clone()).collect();
        assert_eq!(names, [root.join("photo.jpg")]);
        // The user can still add the folder itself.
        assert_eq!(super::scan_skipping(&cache, std::slice::from_ref(&cache)).entries.len(), 1);
    }

    #[test]
    fn shared_prefix_preserves_natural_order() {
        let tails = ["", "2", "02", "0002", "10", "20", "2a", "2A", "x", "X", "/0", ".jpg"];
        for padding in 0..32 {
            for digits in ["", "0", "009", "12345678901234567890"] {
                let prefix = format!("photos/{}{}", "p".repeat(padding), digits);
                for left in tails {
                    for right in tails {
                        let a = format!("{prefix}{left}");
                        let b = format!("{prefix}{right}");
                        assert_eq!(
                            natural_cmp(Path::new(&a), Path::new(&b)),
                            super::natural_bytes(a.as_bytes(), b.as_bytes()),
                            "{a} and {b}"
                        );
                    }
                }
            }
        }
        let left = Path::new("Pictures/Album 12/a.jpg");
        assert_eq!(natural_cmp(left, Path::new("Pictures/Album 12/b.jpg")), Less);
        assert!(super::COMPARED_BYTES.get() <= left.as_os_str().len() - 8);
    }

    #[test]
    fn numbers_compare_by_value() {
        let c = |a: &str, b: &str| natural_cmp(Path::new(a), Path::new(b));
        assert_eq!(c("clip_2.mp4", "clip_10.mp4"), Less);
        assert_eq!(c("clip_10.mp4", "clip_2.mp4"), Greater);
        assert_eq!(c("a/img_001.jpg", "a/img_2.jpg"), Less);
        assert_eq!(c("Ep 9", "ep 10"), Less);
        assert_eq!(c("x", "x"), Equal);
        // A folder's files stay together: "a/z" sorts before "a_b/a".
        assert_eq!(c("a/z.jpg", "a/zz.jpg"), Less);
    }

    /// Full-width digits and letters, as Japanese names have them, sort with
    /// the half-width ones. "第１０話" comes after "第２話" and after "第3話".
    #[test]
    fn full_width_numbers_compare_by_value_too() {
        let c = |a: &str, b: &str| natural_cmp(Path::new(a), Path::new(b));
        assert_eq!(c("第２話.cbz", "第１０話.cbz"), Less);
        assert_eq!(c("第3話.cbz", "第１０話.cbz"), Less);
        assert_eq!(c("第２話.cbz", "第10話.cbz"), Less);
        assert_eq!(c("第１2話.cbz", "第1３話.cbz"), Less, "one number, in both widths");
        assert_eq!(c("第００２話.cbz", "第１０話.cbz"), Less);
        assert_eq!(c("Ｖｏｌ．９", "vol.10"), Less);
        assert_eq!(c("vol.9", "ＶＯＬ．１０"), Less);
        assert_eq!(c("作品　９", "作品 10"), Less, "the full-width space");
        // Two names of one value are still two files.
        assert_ne!(c("第２話", "第2話"), Equal);
        assert_eq!(c("第２話", "第2話"), c("第2話", "第２話").reverse());
        // A full-width slash is a letter of the name, not a folder.
        assert_eq!(c("a/z.jpg", "a／b.jpg"), Less);
    }

    /// Any names sort one way only, however they are compared, and the
    /// bytes skipped at the start change nothing.
    #[test]
    fn mixed_widths_keep_one_order() {
        let parts = ["", "1", "１", "２", "10", "１０", "０", "a", "Ａ", "話", "　", " ", "／", "/", "ー"];
        let mut names = Vec::new();
        for lead in ["", "本", "p１", "pppppp", "ppppppp第"] {
            for a in parts {
                for b in parts {
                    names.push(format!("{lead}{a}{b}"));
                }
            }
        }
        names.sort();
        names.dedup();
        let c = |a: &str, b: &str| natural_cmp(Path::new(a), Path::new(b));
        for a in &names {
            for b in &names {
                let order = c(a, b);
                assert_eq!(order, super::natural_bytes(a.as_bytes(), b.as_bytes()), "{a:?} and {b:?}");
                assert_eq!(order, c(b, a).reverse(), "{a:?} and {b:?}");
                assert_eq!(order == Equal, a == b, "{a:?} and {b:?}");
            }
        }
        let mut sorted = names.clone();
        sorted.sort_by(|a, b| c(a, b));
        for (k, a) in sorted.iter().enumerate() {
            assert!(sorted[k + 1..].iter().all(|b| c(a, b) == Less), "{a:?} before all that follow");
        }
    }

    #[test]
    fn a_drive_below_the_folder_is_found_where_it_is_mounted() {
        let root = Path::new("/p");
        // /p is device 1, /p/nas 2 and /p/nas/old/disk, inside it, 3.
        let device_of = |d: &Path| {
            Some(match d {
                d if d.starts_with("/p/nas/old/disk") => 3,
                d if d.starts_with("/p/nas") => 2,
                _ => 1,
            })
        };
        let found = |dirs: &[&str]| {
            let dirs = dirs.iter().map(|d| (d.into(), device_of(Path::new(d)).unwrap())).collect();
            let mut v = super::drives_below(root, dirs, &device_of);
            v.sort();
            v
        };
        assert_eq!(found(&["/p/nas/a/b", "/p/nas"]), [Path::new("/p/nas")]);
        assert_eq!(found(&["/p/nas/old", "/p/nas/old/disk/x"]), [Path::new("/p/nas"), Path::new("/p/nas/old/disk")]);
        assert!(found(&[]).is_empty());
    }

    #[test]
    fn every_listed_extension_has_its_kind() {
        use super::{Kind, kind_of};
        for e in ["jpg", "JPEG", "jpe", "jfif", "png", "apng", "APNG", "tiff", "heic", "svg", "cr2"] {
            assert_eq!(kind_of(Path::new(&format!("a.{e}"))), Some(Kind::Image), "{e}");
        }
        for e in ["mp4", "MKV", "m2ts", "mts", "mpg", "mpeg", "3gp", "ogv", "ts"] {
            assert_eq!(kind_of(Path::new(&format!("a.{e}"))), Some(Kind::Video), "{e}");
        }
        for e in ["zip", "CBZ", "epub", "rar", "cbr", "7z", "cb7", "tar", "cbt", "pdf"] {
            assert_eq!(kind_of(Path::new(&format!("a.{e}"))), Some(Kind::Book), "{e}");
        }
        for e in ["txt", "mp3", "xmp"] {
            assert_eq!(kind_of(Path::new(&format!("a.{e}"))), None, "{e}");
        }
    }
}
