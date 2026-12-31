//! Books: comic archives (ZIP, CBZ, RAR, CBR, 7z, CB7, TAR, CBT), picture EPUBs
//! and PDFs, read as a run of pages, and how a book is laid out on screen (one
//! page or two side by side, read right to left or left to right).
//!
//! Only the archive's directory and the pages shown are read. Nothing is
//! extracted to disk, except an AVIF page while libmpv reads it (see
//! `loose_page`). A book inside a book (volumes kept in one archive) adds its
//! pages under its own name, one level deep.

#[cfg(any(test, feature = "testing"))]
use std::fs::File;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};

/// Pictures a page can be, besides the NETPBM formats `is_page` also takes.
/// HEIC is not among them.
const PAGE_EXTS: [&str; 13] =
    ["jpg", "jpeg", "jpe", "jfif", "png", "apng", "gif", "webp", "bmp", "tif", "tiff", "avif", "jxl"];

/// Pages larger than this are skipped rather than read into memory.
const PAGE_MAX: u64 = 256 << 20;

fn is_page(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    // macOS adds "__MACOSX/._name" shadows to archives it makes.
    !lower.starts_with("__macosx/")
        && !lower.rsplit('/').next().is_some_and(|f| f.starts_with('.'))
        && lower.rsplit_once('.').is_some_and(|(_, e)| PAGE_EXTS.contains(&e) || crate::media::NETPBM.contains(&e))
}

use crate::archive::PageSize;
use crate::archive::{Archive, Picture};
use crate::contents::Chapter;

mod epub;
mod layout;
mod wide;

pub use wide::{half_of, join_pages, split_wide, wide_pages, wide_pages_rest};

pub use layout::{FirstBook, FirstView, Layout, Rows, Together};

pub use epub::percent_decode;
use epub::{CONTAINER, Side, Spine, epub_order, epub_spine, join};

/// The largest packed book inside a book that is read, as it is read into
/// memory whole. One stored without compression is read where it lies, whatever
/// its size.
const INNER_MAX: u64 = 512 << 20;
const _: () = assert!(crate::solid::window::FILE_MAX >= INNER_MAX && INNER_MAX >= PAGE_MAX);

/// What an open archive is kept under: the path, size and modification time of
/// its file, and the name of the book inside it, empty for the file itself. A
/// book changed on disk is thus opened afresh.
type Key = (std::path::PathBuf, u64, Option<std::time::SystemTime>, String);
type Shared = std::sync::Arc<std::sync::Mutex<Archive>>;
struct Opened {
    key: Key,
    archive: Shared,
    /// When it was last read.
    read: Instant,
    /// The other files it was read with (a RAR set's later volumes) as
    /// they were, so a volume copied in or changed since opens it afresh.
    others: Vec<crate::rarset::Stamp>,
}
static OPEN: std::sync::Mutex<Vec<Opened>> = std::sync::Mutex::new(Vec::new());

/// How many archives stay open.
const OPEN_MAX: usize = 4;

/// How long an archive stays open after it was last read.
const KEEP_OPEN: Duration = Duration::from_secs(15);

/// Closes the archives not read in the `KEEP_OPEN` before `now`, except
/// those of the books in `shown`.
pub fn close_unused(now: Instant, shown: &[std::path::PathBuf]) {
    let unused = take_unused(&mut OPEN.lock().unwrap_or_else(|e| e.into_inner()), now, shown);
    // Closed with the lock let go: a slow drive does not hold up page reads.
    drop(unused);
}

/// Closes the archives in `dir`, which Windows does not let be renamed before.
#[cfg(any(test, feature = "testing"))]
pub fn close_in(dir: &Path) {
    OPEN.lock().unwrap().retain(|o| !o.key.0.starts_with(dir));
}

/// Takes out of `open` what `close_unused` closes.
fn take_unused(open: &mut Vec<Opened>, now: Instant, shown: &[std::path::PathBuf]) -> Vec<Opened> {
    let (kept, unused) = std::mem::take(open)
        .into_iter()
        .partition(|o| shown.contains(&o.key.0) || now.saturating_duration_since(o.read) < KEEP_OPEN);
    *open = kept;
    unused
}

#[cfg(any(test, feature = "testing"))]
std::thread_local! {
    pub(crate) static OPENS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How often this thread read a book inside a book whole.
    static INNER_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The book at `path`, or with `inner` the book of that name inside it.
fn open(path: &Path, inner: Option<&str>) -> Result<Shared> {
    open_as(key_of(path, inner)?, path, inner)
}

/// `open`, with the key it is kept under.
fn open_as(key: Key, path: &Path, inner: Option<&str>) -> Result<Shared> {
    if let Some(a) =
        HELD.with(|h| h.borrow().as_ref().filter(|(k, a)| *k == key && !a.is_poisoned()).map(|(_, a)| a.clone()))
    {
        return Ok(a);
    }
    let found = OPEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|o| o.key == key && !o.archive.is_poisoned())
        .map(|o| (o.archive.clone(), o.others.clone()));
    // A set's other volumes are looked at with the cache let go, so one on
    // a network drive that does not answer holds up no other book.
    if let Some((a, others)) = found
        && others.iter().all(crate::rarset::unchanged)
    {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = open.iter().position(|o| std::sync::Arc::ptr_eq(&o.archive, &a)) {
            let mut o = open.remove(k);
            o.read = Instant::now();
            open.push(o);
        }
        return Ok(a);
    }
    // Opened with the cache let go: a book inside a book opens the outer one
    // through it first.
    #[cfg(any(test, feature = "testing"))]
    OPENS.set(OPENS.get() + 1);
    let (archive, others) = match inner {
        None => {
            let archive = Archive::open(path)?;
            let others = archive.other_files().to_vec();
            (archive, others)
        }
        // A book inside a set is read again when the set's volumes change,
        // as the set is.
        Some(name) => {
            let outer = open(path, None)?;
            let mut outer = lock(&outer)?;
            let lies = outer.span(name).and_then(|span| Archive::open_span(path, span).ok());
            let archive = match lies {
                Some(archive) => archive,
                None => {
                    #[cfg(any(test, feature = "testing"))]
                    INNER_READS.set(INNER_READS.get() + 1);
                    let data = outer.read(name, INNER_MAX)?;
                    Archive::from_bytes(data).with_context(|| format!("open {name} in {}", path.display()))?
                }
            };
            (archive, outer.other_files().to_vec())
        }
    };
    let a = std::sync::Arc::new(std::sync::Mutex::new(archive));
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let (before, mut kept): (Vec<_>, Vec<_>) =
        std::mem::take(&mut *open).into_iter().partition(|o| (&o.key.0, &o.key.3) == (&key.0, &key.3));
    kept.push(Opened { key, archive: a.clone(), read: Instant::now(), others });
    let oldest = (kept.len() > OPEN_MAX).then(|| kept.remove(0));
    *open = kept;
    drop(open);
    // Closed with the others let go, as a slow drive takes its time (see `close_unused`).
    drop((before, oldest));
    Ok(a)
}

std::thread_local! {
    /// The book this thread holds open (see `hold`).
    static HELD: std::cell::RefCell<Option<(Key, Shared)>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with the book at `path` kept open for this thread.
///
/// What `f` reads of it comes from one opening, even when other books push it
/// out of the few kept open (`OPEN_MAX`) meanwhile. A tile reads the page list,
/// then the cover, and 28 thumbnail workers on a 32-thread PC share 4 places.
pub fn hold<T>(path: &Path, f: impl FnOnce() -> T) -> T {
    /// Puts back what the thread held before, also when `f` panics.
    struct Restore(Option<(Key, Shared)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0.take();
            HELD.with(|h| h.replace(before));
        }
    }
    // The key first: a book written over in between is then not taken for
    // the one opened.
    let held = key_of(path, None).and_then(|k| Ok((k.clone(), open_as(k, path, None)?))).ok();
    let _restore = Restore(HELD.with(|h| h.replace(held)));
    f()
}

/// What `open` keeps a book under: its path, size and time, and the book
/// inside it, if any.
fn key_of(path: &Path, inner: Option<&str>) -> Result<Key> {
    let md = std::fs::metadata(path).with_context(|| format!("open {}", path.display()))?;
    Ok((path.to_path_buf(), md.len(), md.modified().ok(), inner.unwrap_or_default().to_owned()))
}

/// The other files the open book at `path` (or `inner` in it) was read
/// with, opening it if need be, for the tests.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn others_of(path: &Path, inner: Option<&str>) -> Vec<crate::rarset::Stamp> {
    let a = open(path, inner).unwrap();
    let open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    open.iter().find(|o| std::sync::Arc::ptr_eq(&o.archive, &a)).map_or_default(|o| o.others.clone())
}

fn lock(a: &Shared) -> Result<std::sync::MutexGuard<'_, Archive>> {
    a.lock().map_err(|_| anyhow::anyhow!("archive decoder previously failed"))
}

/// Waits for `name` of a solid 7z to be decoded, leaving the archive to those
/// who read other pages meanwhile. Any other archive needs no wait. An error
/// shows when the page is read.
fn wait_decoded(a: &Shared, name: &str, read_on: bool) {
    let wait = lock(a).ok().and_then(|mut a| a.decode_solid(name, read_on).ok().flatten());
    if let Some(wait) = wait {
        wait.wait();
    }
}

/// The book's pages that read without decoding all of it once its first page
/// `first` has been read (a solid 7z, see `Archive::cheap_names`). None for a
/// book whose every page reads on its own.
pub fn cheap_pages(path: &Path, first: &str) -> Option<Vec<String>> {
    lock(&open(path, None).ok()?).ok()?.cheap_names(first)
}

/// Whether page `name` of the book at `path` is in an archive unpacked from
/// its start again for every page (see `Archive::starts_over`). It may be in
/// a book inside that one.
pub fn starts_over(path: &Path, name: &str) -> bool {
    let name = half_of(name).map_or(name, |(_, page)| page);
    let inner = name.match_indices('/').map(|(k, _)| &name[..k]).find(|n| is_book(Path::new(n)));
    let from = inner.and_then(|n| open(path, Some(n)).ok()).map_or_else(|| open(path, None), Ok);
    from.is_ok_and(|a| lock(&a).is_ok_and(|a| a.starts_over()))
}

/// How a book says it is laid out. A choice the user made comes first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Says {
    pub rtl: Option<bool>,
    /// Whether its first page stands alone in a spread.
    pub cover: Option<bool>,
    /// The other pages, from 0, that stand alone in a spread.
    pub alone: std::sync::Arc<std::collections::BTreeSet<usize>>,
    /// The places of its spreads, where it says which side each page is on, with
    /// the page there. `settle` makes `cover` and `alone` of them.
    places: std::sync::Arc<Vec<(Option<usize>, Option<Side>)>>,
}

impl Says {
    /// Works out which pages stand alone, as their sides say and as those that
    /// are `wide` do.
    ///
    /// Two places pair where the first may be on the side a spread starts with
    /// and the next on the other.
    pub fn settle(&mut self, wide: &[bool]) {
        if self.places.is_empty() {
            return;
        }
        let rtl = self.rtl.unwrap_or(false);
        let (first, second) = if rtl { (Side::Right, Side::Left) } else { (Side::Left, Side::Right) };
        let side = |k: usize| {
            let &(page, side) = self.places.get(k)?;
            let wide = page.is_some_and(|p| wide.get(p).copied().unwrap_or(false));
            Some(if wide { Some(Side::Center) } else { side })
        };
        let mut alone = std::collections::BTreeSet::new();
        let mut k = 0;
        while k < self.places.len() {
            let starts = side(k).flatten().is_none_or(|s| s == first);
            let ends = side(k + 1).is_some_and(|next| next.is_none_or(|s| s == second));
            // A first page that says nothing, and none after it, is the cover.
            let cover = k == 0 && side(0).flatten().is_none() && side(1).flatten().is_none();
            if starts && ends && !cover {
                // Beside a page with no picture, the other is alone.
                if let (Some(page), None) | (None, Some(page)) = (self.places[k].0, self.places[k + 1].0) {
                    alone.insert(page);
                }
                k += 2;
            } else {
                alone.extend(self.places[k].0);
                k += 1;
            }
        }
        self.cover = Some(alone.remove(&0));
        self.alone = std::sync::Arc::new(alone);
    }
}

/// What the book at `path` says of its layout, in its ComicInfo.xml (`comic`),
/// its EPUB package or its PDF catalog.
pub fn says(path: &Path, comic: Option<&crate::comic_info::ComicInfo>) -> Says {
    if let Some(comic) = comic {
        let mut alone: std::collections::BTreeSet<usize> = comic.alone.iter().copied().collect();
        let cover = alone.remove(&0).then_some(true);
        return Says { rtl: comic.rtl, cover, alone: std::sync::Arc::new(alone), ..Default::default() };
    }
    crate::decoder::guard(path, || {
        let shared = open(path, None)?;
        let mut a = lock(&shared)?;
        if let Some(rtl) = a.pdf_rtl() {
            return Ok(Says { rtl: Some(rtl), ..Default::default() });
        }
        let names = a.names();
        // Read again from the start for each file, as a solid 7z, no EPUB is.
        let epub = names.iter().any(|n| n == CONTAINER) && !a.starts_over();
        Ok(epub.then(|| epub_spine(&mut a, &names)).flatten().map_or_default(Spine::says))
    })
    .unwrap_or_default()
}

/// The table of contents of the book at `path`, in its own page numbers. Empty
/// for a book without one, which goes for all but EPUBs and PDFs.
pub fn contents(path: &Path) -> Vec<Chapter> {
    crate::decoder::guard(path, || {
        let shared = open(path, None)?;
        let mut a = lock(&shared)?;
        if let Some(chapters) = a.pdf_contents() {
            return Ok(chapters);
        }
        let names = a.names();
        // As in `says`.
        if !names.iter().any(|n| n == CONTAINER) || a.starts_over() {
            return Ok(Vec::new());
        }
        let Some(spine) = epub_spine(&mut a, &names) else { return Ok(Vec::new()) };
        let Some((table, ncx, xml)) = spine.table.as_ref().and_then(|(t, ncx)| Some((t, *ncx, read_text(&mut a, t)?)))
        else {
            return Ok(Vec::new());
        };
        // Pages are read meanwhile.
        drop(a);
        let dir = table.rsplit_once('/').map_or("", |(d, _)| d);
        let page_of = |link: &str| {
            let to = join(dir, link);
            let page = spine.docs.iter().find(|(doc, _)| *doc == to).map(|(_, page)| *page);
            page.filter(|&page| page < spine.pages.len())
        };
        Ok(if ncx { crate::contents::of_ncx(&xml, page_of) } else { crate::contents::of_nav(&xml, page_of) })
    })
    .unwrap_or_default()
}

/// What the book at `path` says about itself (see the module `comic_info`).
///
/// With the book's `first` page, as it opens, it is read only if that does not
/// hold up the page, which it may in a large solid 7z.
pub fn comic_info(path: &Path, first: Option<&str>) -> Option<crate::comic_info::ComicInfo> {
    crate::decoder::guard(path, || {
        let shared = open(path, None)?;
        let name = {
            let a = lock(&shared)?;
            let names = a
                .names()
                .into_iter()
                .filter(|n| n.rsplit('/').next().is_some_and(|f| f.eq_ignore_ascii_case(crate::comic_info::NAME)));
            // That of the book itself, before one in a folder of it.
            let Some(name) = names.min_by_key(|n| n.matches('/').count()) else { return Ok(None) };
            let later = first.and_then(|first| a.opens_with(first)).is_some_and(|soon| !soon.contains(&name));
            if later || a.starts_over() {
                return Ok(None);
            }
            name
        };
        wait_decoded(&shared, &name, true);
        let data = lock(&shared)?.read(&name, 1 << 20)?;
        Ok(Some(crate::comic_info::parse(&data)))
    })
    .unwrap_or_default()
}

/// The pages of the book at `path`, in reading order. They are an EPUB's spine,
/// or the archive's pictures in natural name order.
pub fn pages(path: &Path) -> Result<Vec<String>> {
    crate::decoder::guard(path, || pages_inner(path, false))
}

/// The first of `pages`, its cover. Of the books inside the book, only the
/// one it is in is opened.
pub fn first_page(path: &Path) -> Result<String> {
    crate::decoder::guard(path, || pages_inner(path, true)).map(|mut v| v.swap_remove(0))
}

/// The book's pages, or with `cover` those of the first of its parts to
/// have any.
fn pages_inner(path: &Path, cover: bool) -> Result<Vec<String>> {
    let (names, order) = book_pages(&open(path, None)?)?;
    if let Some(order) = order {
        if order.is_empty() {
            bail!("an EPUB without pictures (text books are not supported)");
        }
        return Ok(order);
    }
    // Each picture alone, each book inside with its pages, in name order.
    let mut parts: Vec<&String> = names.iter().filter(|n| is_page(n) || is_book(Path::new(n))).collect();
    parts.sort_by(|a, b| crate::media::natural_cmp(Path::new(a), Path::new(b)));
    let mut v: Vec<String> = Vec::new();
    for n in parts {
        if is_page(n) {
            v.push(n.clone());
        } else if let Ok((inner_names, inner_order)) = open(path, Some(n)).and_then(|a| book_pages(&a)) {
            let pages = inner_order.unwrap_or_else(|| sorted_pages(inner_names));
            v.extend(pages.into_iter().map(|p| format!("{n}/{p}")));
        }
        if cover && !v.is_empty() {
            break;
        }
    }
    if v.is_empty() {
        bail!("no pictures in the archive");
    }
    Ok(v)
}

/// How long opening a book spends at most reading its pages' sizes.
///
/// A ZIP or a TAR reads each page's first bytes (30,000 ZIP pages in about 0.6
/// s). A RAR or 7z decodes each page whole, and the pages not read by then
/// count as not wide.
const WIDE_BUDGET: std::time::Duration = std::time::Duration::from_millis(1500);

/// The marker folders put in front of the name of a half of a wide page. The
/// page "p03.jpg" cut in two is "#left/p03.jpg" and "#right/p03.jpg". The name
/// keeps its extension, so the half decodes as the page does.
pub const HALVES: [&str; 2] = ["#left", "#right"];

/// The file names of a book, and its pages in spine order if it is an EPUB.
fn book_pages(a: &Shared) -> Result<(Vec<String>, Option<Vec<String>>)> {
    let mut a = lock(a)?;
    let names = a.names();
    let order = epub_order(&mut a, &names);
    Ok((names, order))
}

/// The pictures among `names`, in natural name order.
fn sorted_pages(names: Vec<String>) -> Vec<String> {
    let mut v: Vec<String> = names.into_iter().filter(|n| is_page(n)).collect();
    v.sort_by(|a, b| crate::media::natural_cmp(Path::new(a), Path::new(b)));
    v
}

/// Whether `path` is a book, by its name.
fn is_book(path: &Path) -> bool {
    crate::media::kind_of(path) == Some(crate::media::Kind::Book)
}

/// A page as a picture entry. Its path is the book's path with the page's name
/// inside it, which `read_picture_at` understands.
pub fn page_entry(book: &crate::media::Entry, name: &str) -> crate::media::Entry {
    crate::media::Entry {
        id: 0,
        path: book.path.join(name),
        kind: crate::media::Kind::Image,
        size: book.size,
        mtime: book.mtime,
        mtime_ns: book.mtime_ns,
    }
}

/// Reads a file, or a page of a book given as `<book path>/<page name>`. A
/// drawn page (a PDF's) is drawn at `size`.
pub fn read_picture_at(path: &Path, size: PageSize) -> std::io::Result<Picture> {
    let err = match std::fs::read(path) {
        Ok(d) => return Ok(Picture::Encoded(d)),
        Err(e) => e,
    };
    // A page inside a book: the nearest parent that is a book file.
    for book in path.ancestors().skip(1) {
        if is_book(book) && book.is_file() {
            let name = path.strip_prefix(book).map_err(std::io::Error::other)?;
            let name = name.to_string_lossy().replace('\\', "/");
            // A half of a wide page reads the whole page (decoding cuts it).
            let name = half_of(&name).map_or(name.as_str(), |(_, page)| page);
            return read_page(book, name, size).map_err(std::io::Error::other);
        }
    }
    Err(err)
}

#[cfg(any(test, feature = "testing"))]
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    read_picture_at(path, PageSize::Viewer).map(Picture::into_bytes)
}

/// The picture on page `name` of the book at `path`.
fn read_page(path: &Path, name: &str, size: PageSize) -> Result<Picture> {
    crate::decoder::guard(&path.join(name), || read_page_inner(path, name, size))
}

fn read_page_inner(path: &Path, name: &str, size: PageSize) -> Result<Picture> {
    // A page of a book inside this one: "<inner book>/<page>".
    for (k, _) in name.match_indices('/') {
        let (inner, page) = (&name[..k], &name[k + 1..]);
        if is_book(Path::new(inner))
            && let Ok(a) = open(path, Some(inner))
        {
            wait_decoded(&a, page, false);
            return lock(&a)?.picture_at(page, PAGE_MAX, size);
        }
    }
    let a = open(path, None)?;
    wait_decoded(&a, name, false);
    lock(&a)?.picture_at(name, PAGE_MAX, size)
}

/// The text of member `name`, if it is there and small.
fn read_text(z: &mut Archive, name: &str) -> Option<String> {
    String::from_utf8(z.read(name, 4 << 20).ok()?).ok()
}

#[cfg(any(test, feature = "testing"))]
pub mod tests;
