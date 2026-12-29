//! Books: comic archives (ZIP, CBZ, RAR, CBR, 7z, CB7, TAR, CBT), picture EPUBs
//! and PDFs, read as a run of pages, and how a book is laid out on screen (one
//! page or two side by side, read right to left or left to right).
//!
//! Only the archive's directory and the pages shown are read. Nothing is
//! extracted to disk, except an AVIF page while libmpv reads it (see
//! `loose_page`). A book inside a book (volumes kept in one archive) adds its
//! pages under its own name, one level deep.

#[cfg(test)]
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
use crate::prefs::{FirstBook, FirstView};
use crate::xml::{attr, tags};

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
#[cfg(test)]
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

#[cfg(test)]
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
    #[cfg(test)]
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
                    #[cfg(test)]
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
    open.retain(|o| (&o.key.0, &o.key.3) != (&key.0, &key.3));
    open.push(Opened { key, archive: a.clone(), read: Instant::now(), others });
    if open.len() > OPEN_MAX {
        open.remove(0);
    }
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
pub(crate) fn hold<T>(path: &Path, f: impl FnOnce() -> T) -> T {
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
#[cfg(test)]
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
pub(crate) fn starts_over(path: &Path, name: &str) -> bool {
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
pub(crate) fn says(path: &Path, comic: Option<&crate::comic_info::ComicInfo>) -> Says {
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
pub(crate) fn contents(path: &Path) -> Vec<Chapter> {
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
pub(crate) fn comic_info(path: &Path, first: Option<&str>) -> Option<crate::comic_info::ComicInfo> {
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

/// Which half of a page `name` is (false the left, true the right), and the
/// page's own name. None for a whole page.
pub fn half_of(name: &str) -> Option<(bool, &str)> {
    let (dir, rest) = name.split_once('/')?;
    HALVES.iter().position(|h| *h == dir).map(|k| (k == 1, rest))
}

/// Cuts each wide one of `pages` (see `wide_pages`) into its two halves, the
/// one read first in front, which is the right one in a book read right to
/// left.
///
/// Also gives which pages are wide still (none of the halves) and, for each
/// page of the new list, its place in `pages`.
pub fn split_wide(pages: &[String], wide: &[bool], rtl: bool) -> (Vec<String>, Vec<bool>, Vec<usize>) {
    let mut split = Vec::with_capacity(pages.len());
    let mut orig = Vec::with_capacity(pages.len());
    for (k, name) in pages.iter().enumerate() {
        if wide.get(k).copied().unwrap_or(false) {
            let (first, second) = if rtl { (HALVES[1], HALVES[0]) } else { (HALVES[0], HALVES[1]) };
            split.push(format!("{first}/{name}"));
            split.push(format!("{second}/{name}"));
            orig.extend([k, k]);
        } else {
            split.push(name.clone());
            orig.push(k);
        }
    }
    let still_wide = vec![false; split.len()];
    (split, still_wide, orig)
}

/// Which of `pages` (as `pages` lists them) of the book at `path` are wider
/// than tall, turned upright by their EXIF orientation. A spread shows such a
/// page alone, as it is two printed pages scanned as one.
///
/// The sizes are read for about 1.5 s at most, so a large RAR or 7z opens
/// without a wait. The pages past that are taken as not wide, and the second
/// value is the first of them (None: every page was read). `wide_pages_rest`
/// reads them. Pages from `upto` on are left to it too, so a book opened at its
/// start shows its first page without waiting for the sizes of the others.
pub fn wide_pages(path: &Path, pages: &[String], upto: usize) -> (Vec<bool>, Option<usize>) {
    let read = move |k: usize| k < upto;
    crate::decoder::guard(path, || Ok(wide_pages_inner(path, pages, Some(WIDE_BUDGET), &[], &read)))
        .unwrap_or_else(|_| (vec![false; pages.len()], None))
}

/// Reads the pages `wide_pages` did not, however long it takes, in the
/// background once the book shows. `known` is what it found of the first
/// `known.len()` pages.
///
/// `go_on` is asked before each page. None when it said to stop (the book was
/// closed).
pub fn wide_pages_rest(path: &Path, pages: &[String], known: &[bool], go_on: &dyn Fn() -> bool) -> Option<Vec<bool>> {
    // Asking it holds nothing a panic could leave half changed. Wrapped
    // whole: a closure reading `.0` would capture the bare field.
    let go_on = std::panic::AssertUnwindSafe(move |_: usize| go_on());
    crate::decoder::guard(path, || Ok(wide_pages_inner(path, pages, None, known, &*go_on)))
        .ok()
        .filter(|(_, stopped)| stopped.is_none())
        .map(|(wide, _)| wide)
}

/// Reads pages from `known.len()` on (the ones before are `known`), until
/// `budget` runs out or `go_on` says no. The second value is the first page not
/// read.
fn wide_pages_inner(
    path: &Path,
    pages: &[String],
    budget: Option<std::time::Duration>,
    known: &[bool],
    go_on: &dyn Fn(usize) -> bool,
) -> (Vec<bool>, Option<usize>) {
    let start = std::time::Instant::now();
    let Ok(outer) = open(path, None) else { return (vec![false; pages.len()], None) };
    if let Some(sizes) = lock(&outer).ok().and_then(|a| a.pdf_sizes()) {
        return ((0..pages.len()).map(|k| sizes.get(k).is_some_and(|&(w, h)| w > h)).collect(), None);
    }
    // While the book opens, a large solid 7z stops at the pages its cover's
    // read gives: the next one decodes all of it.
    let enough = budget.and_then(|_| lock(&outer).ok()?.opens_with(pages.first()?));
    // Later, one too large to keep is gone through once, in an archive of
    // its own, so the pages turned to meanwhile do not wait for it.
    let mut swept = std::collections::HashMap::new();
    if budget.is_none() && lock(&outer).is_ok_and(|a| a.starts_over()) {
        let mut stopped = !go_on(known.len());
        let read = if stopped {
            Ok(())
        } else {
            crate::archive::Archive::open(path).and_then(|mut a| {
                let mut on = || {
                    stopped = !go_on(known.len());
                    !stopped
                };
                a.each_file(PAGE_MAX, &mut on, &mut |name, data| {
                    if is_page(name) {
                        swept.insert(name.to_owned(), upright_size(data).is_some_and(|(w, h)| w > h));
                    }
                })
            })
        };
        if stopped {
            return (vec![false; pages.len()], Some(known.len()));
        }
        // Damaged from some file on: those are not tried one by one.
        if read.is_err() {
            for name in pages {
                swept.entry(name.clone()).or_insert(false);
            }
        }
    }
    let mut unread = None;
    // The page sizes of each PDF inside, read once: its pages are not drawn.
    let mut inner_pdfs: std::collections::HashMap<&str, Option<Vec<(f32, f32)>>> = Default::default();
    let mut wide = Vec::with_capacity(pages.len());
    for (k, name) in pages.iter().enumerate() {
        if let Some(&w) = known.get(k) {
            wide.push(w);
            continue;
        }
        if let Some(&w) = swept.get(name) {
            wide.push(w);
            continue;
        }
        if enough.as_ref().is_some_and(|names| !names.contains(name)) {
            unread.get_or_insert(k);
        }
        if unread.is_some() || budget.is_some_and(|b| start.elapsed() > b) || !go_on(k) {
            unread.get_or_insert(k);
            wide.push(false);
            continue;
        }
        // A page of a book inside this one: "<inner book>/<page>".
        let inner = name.match_indices('/').find_map(|(k, _)| {
            let (book, page) = (&name[..k], &name[k + 1..]);
            is_book(Path::new(book)).then(|| open(path, Some(book)).ok().map(|a| (book, a, page))).flatten()
        });
        let a = match &inner {
            Some((book, a, page)) => {
                let sizes = inner_pdfs.entry(book).or_insert_with(|| lock(a).ok().and_then(|a| a.pdf_sizes()));
                if let Some(sizes) = sizes {
                    let k = page.strip_suffix(".bmp").and_then(|n| n.parse::<usize>().ok());
                    wide.push(k.and_then(|k| sizes.get(k.wrapping_sub(1))).is_some_and(|&(w, h)| w > h));
                    continue;
                }
                a.clone()
            }
            None => outer.clone(),
        };
        let member = inner.as_ref().map_or(name.as_str(), |(_, _, page)| page);
        wait_decoded(&a, member, true);
        let Ok(mut a) = lock(&a) else {
            wide.push(false);
            continue;
        };
        // A size past the first bytes (a large EXIF block before it): the
        // whole page.
        let size = match a.head(member, PAGE_MAX) {
            Ok(d) if d.len() as u64 >= crate::archive::HEAD_MAX => {
                upright_size(&d).or_else(|| a.read(member, PAGE_MAX).ok().and_then(|d| upright_size(&d)))
            }
            Ok(d) => upright_size(&d),
            Err(_) => None,
        };
        wide.push(size.is_some_and(|(w, h)| w > h));
    }
    (wide, unread)
}

/// The size of the picture whose first bytes are `data`, turned upright.
fn upright_size(data: &[u8]) -> Option<(u32, u32)> {
    // The image crate reads neither of these.
    if let Some(size) = crate::jxl::upright_size(data) {
        return Some(size);
    }
    if data.get(4..8) == Some(b"ftyp") {
        return crate::heif::read_from(&mut std::io::Cursor::new(data))?.upright_size();
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    let o = match reader.format()? {
        image::ImageFormat::Jpeg => crate::orient::jpeg_orientation(data),
        image::ImageFormat::WebP => crate::orient::webp_orientation(data),
        _ => return Some(crate::orient::shown_size(&mut reader.into_decoder().ok()?)),
    };
    Some(crate::orient::upright_size(reader.into_dimensions().ok()?, o))
}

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
pub(crate) fn read_picture_at(path: &Path, size: PageSize) -> std::io::Result<Picture> {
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

#[cfg(test)]
pub(crate) fn read(path: &Path) -> std::io::Result<Vec<u8>> {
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

/// The package document's path in the archive, as container.xml names it.
fn package_path(full_path: &str) -> String {
    percent_decode(full_path)
}

/// For an EPUB, its pictures in spine order. None for archives that are not
/// EPUBs.
fn epub_order(z: &mut Archive, names: &[String]) -> Option<Vec<String>> {
    epub_spine(z, names).map(|spine| spine.pages)
}

const CONTAINER: &str = "META-INF/container.xml";

/// Where a page of a fixed-layout EPUB goes in a spread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Center,
}

/// An EPUB's pictures in spine order, with the places of its spreads and the
/// direction it goes. A document without a picture has a place if it says its
/// side.
struct Spine {
    pages: Vec<String>,
    places: Vec<(Option<usize>, Option<Side>)>,
    rtl: Option<bool>,
    /// Each document with the page it shows, or the next one for one without a
    /// picture.
    docs: Vec<(String, usize)>,
    /// The table of contents, and whether it is an NCX file. Otherwise it is the
    /// navigation document.
    table: Option<(String, bool)>,
}

impl Spine {
    fn says(self) -> Says {
        if self.places.iter().all(|(_, side)| side.is_none()) {
            return Says { rtl: self.rtl, ..Default::default() };
        }
        // With no direction said, an EPUB goes left to right.
        let rtl = Some(self.rtl.unwrap_or(false));
        let mut says = Says { rtl, places: std::sync::Arc::new(self.places), ..Default::default() };
        says.settle(&[]);
        says
    }
}

/// Reads an EPUB's spine. Each document in it is its pictures one after another, or the
/// spine lists the pictures themselves.
///
/// With a fixed layout a document is one page, whose picture comes first and may have
/// others laid over it.
fn epub_spine(z: &mut Archive, names: &[String]) -> Option<Spine> {
    let container = read_text(z, CONTAINER)?;
    let opf_path = package_path(&tags(&container, "rootfile").find_map(|t| attr(t, "full-path"))?);
    let opf = read_text(z, &opf_path)?;
    let base = opf_path.rsplit_once('/').map_or("", |(d, _)| d);
    // id -> href from the manifest.
    let mut manifest = Vec::new();
    for item in tags(&opf, "item") {
        if let (Some(id), Some(href)) = (attr(item, "id"), attr(item, "href")) {
            manifest.push((id, join(base, &href)));
        }
    }
    let fixed = opf.contains("pre-paginated")
        || tags(&opf, "meta").any(|t| {
            attr(t, "name").is_some_and(|n| n == "fixed-layout") && attr(t, "content").is_some_and(|c| c == "true")
        });
    let direction = tags(&opf, "spine").find_map(|t| attr(t, "page-progression-direction"));
    let rtl = match direction.as_deref() {
        Some("rtl") => Some(true),
        Some("ltr") => Some(false),
        _ => None,
    };
    let side = |itemref: &str| {
        let properties = attr(itemref, "properties")?;
        properties.split_whitespace().find_map(|p| match p.strip_prefix("rendition:").unwrap_or(p) {
            "page-spread-left" => Some(Side::Left),
            "page-spread-right" => Some(Side::Right),
            "page-spread-center" => Some(Side::Center),
            _ => None,
        })
    };
    // The navigation document, before the NCX file kept for old readers.
    let table = |kind: fn(&str) -> bool| {
        let href = tags(&opf, "item").find(|item| kind(item)).and_then(|item| attr(item, "href"));
        href.map(|href| join(base, &href))
    };
    let table = table(|item| attr(item, "properties").is_some_and(|p| p.split_whitespace().any(|p| p == "nav")))
        .map(|nav| (nav, false))
        .or_else(|| {
            let ncx = table(|item| attr(item, "media-type").is_some_and(|m| m == "application/x-dtbncx+xml"));
            ncx.map(|ncx| (ncx, true))
        });
    let (mut out, mut places, mut docs) = (Vec::new(), Vec::new(), Vec::new());
    for itemref in tags(&opf, "itemref") {
        let Some(idref) = attr(itemref, "idref") else { continue };
        let Some((_, href)) = manifest.iter().find(|(id, _)| *id == idref) else { continue };
        docs.push((href.clone(), out.len()));
        if is_page(href) {
            places.push((Some(out.len()), side(itemref)));
            out.push(href.clone());
            continue;
        }
        let Some(doc) = read_text(z, href) else { continue };
        let dir = href.rsplit_once('/').map_or("", |(d, _)| d);
        // A picture page holds an <img src> or SVG <image xlink:href>.
        let mut all: Vec<String> = tags(&doc, "img").filter_map(|t| attr(t, "src")).collect();
        if all.is_empty() {
            all.extend(tags(&doc, "image").filter_map(|t| attr(t, "xlink:href").or_else(|| attr(t, "href"))));
        }
        let mut all = all.into_iter().map(|src| join(dir, &src)).take(if fixed { 1 } else { usize::MAX });
        let side = side(itemref);
        let src = all.next().filter(|p| names.contains(p));
        // A cover and a title page with one picture show it once. A blank page used
        // again further on has its place there.
        let again = out.len() == 1 && src.as_ref() == out.last();
        if again && let Some((_, page)) = docs.last_mut() {
            *page = out.len() - 1;
        }
        match src.filter(|_| !again) {
            Some(p) => {
                places.push((Some(out.len()), side));
                out.push(p);
            }
            None if side.is_some() => places.push((None, side)),
            None => {}
        }
        // One shown again in its own document (a panel of a page enlarged, a line between
        // paragraphs) is no page more.
        let from = docs.last().map_or(out.len(), |(_, page)| *page);
        for p in all.filter(|p| names.contains(p)) {
            if !out[from..].contains(&p) {
                places.push((Some(out.len()), None));
                out.push(p);
            }
        }
    }
    Some(Spine { pages: out, places, rtl, docs, table })
}

/// A URL path with its percent-escapes ("%20", "caf%C3%A9") decoded. A "%"
/// not followed by two hex digits stays as it is.
pub(crate) fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// `href` relative to the folder `dir` inside the archive, with "./" and
/// "../" resolved.
fn join(dir: &str, href: &str) -> String {
    let href = percent_decode(href.split('#').next().unwrap_or(href));
    let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The rows of a vertical column.
#[derive(Debug)]
pub enum Rows {
    /// This many, a page in each. A folder's column has as many as it has files, and every
    /// step of a scroll asks for them.
    Each(usize),
    /// Those that start at these pages.
    From(Vec<usize>),
}

impl Rows {
    pub fn len(&self) -> usize {
        match self {
            Rows::Each(n) => *n,
            Rows::From(starts) => starts.len(),
        }
    }

    /// The first page of row `r`, or 0 past the last row.
    pub fn start(&self, r: usize) -> usize {
        match self {
            Rows::Each(n) => Some(r).filter(|r| r < n),
            Rows::From(starts) => starts.get(r).copied(),
        }
        .unwrap_or(0)
    }

    /// The row that page `page` is in, the last one for a page past the end.
    pub fn holding(&self, page: usize) -> usize {
        match self {
            Rows::Each(n) => page.min(n.saturating_sub(1)),
            Rows::From(starts) => starts.partition_point(|&s| s <= page).saturating_sub(1),
        }
    }

    #[cfg(test)]
    pub fn to_vec(&self) -> Vec<usize> {
        (0..self.len()).map(|r| self.start(r)).collect()
    }
}

/// How a book is laid out in a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Two pages side by side (a spread); the cover stays alone.
    pub spread: bool,
    /// Read right to left, as Japanese manga. In a spread the later page is
    /// then on the left.
    pub rtl: bool,
    /// The pages one under another, scrolled (see `strip`). With `spread` the
    /// rows hold two pages side by side.
    pub vertical: bool,
    /// With `spread`, the first page alone, as a comic's cover ("comic"),
    /// or paired from the first page on ("two pages").
    pub cover: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Layout { spread: true, rtl: true, vertical: false, cover: true }
    }
}

impl Layout {
    /// How a book opens that was never set to another layout, which is as the
    /// settings say (`first`). What the book `says` of its direction and its
    /// cover comes before them.
    pub fn of_book(says: &Says, first: FirstBook) -> Self {
        Layout {
            spread: first.view == FirstView::Spread,
            rtl: says.rtl.unwrap_or(first.rtl),
            vertical: first.view == FirstView::Vertical,
            cover: says.cover.unwrap_or(true),
        }
    }

    /// The layout as the number the database keeps. Bit 3 set means no cover,
    /// because layouts saved before that bit existed kept the cover alone, and
    /// still do.
    pub fn to_bits(self) -> i64 {
        i64::from(self.spread) | i64::from(self.rtl) << 1 | i64::from(self.vertical) << 2 | i64::from(!self.cover) << 3
    }

    pub fn from_bits(v: i64) -> Self {
        Layout { spread: v & 1 != 0, rtl: v & 2 != 0, vertical: v & 4 != 0, cover: v & 8 == 0 }
    }

    /// The first page that starts a pair, which is 1 with the cover alone, else
    /// 0.
    fn first_pair(self) -> usize {
        usize::from(self.cover)
    }

    /// The first page of the view holding page `p`. With the cover alone the
    /// views after it are pages 1-2, 3-4 and so on. Without the cover they are
    /// 0-1, 2-3.
    #[cfg(test)]
    fn view_start(self, p: usize) -> usize {
        self.view_start_in(p, &|_| false)
    }

    /// As `view_start`, with the pages `alone` says stand alone (a video or
    /// a book among a folder's pictures) never paired.
    pub fn view_start_in(self, p: usize, alone: &dyn Fn(usize) -> bool) -> usize {
        self.start_of(self.two(), p, alone)
    }

    /// Whether page `s`, the first of a view or row, has the next beside it
    /// (`two` pages a view or row) among `n`.
    fn pairs(self, two: bool, s: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> bool {
        two && s >= self.first_pair() && s + 1 < n && !alone(s) && !alone(s + 1)
    }

    /// The first page of the view or row holding page `p`.
    ///
    /// Pages pair from the first pair on, each pair after the last, and pairing
    /// starts again after a page that stands alone. A wide page (a spread
    /// scanned as one) thus leaves the pages after it paired as the book prints
    /// them.
    fn start_of(self, two: bool, p: usize, alone: &dyn Fn(usize) -> bool) -> usize {
        let mut s = 0;
        loop {
            let len = if self.pairs(two, s, p + 1, alone) { 2 } else { 1 };
            if s + len > p {
                return s;
            }
            s += len;
        }
    }

    /// The pages of the view starting at `start`, one, or two in a spread (the
    /// cover and a last odd page stay alone).
    #[cfg(test)]
    pub fn view(self, start: usize, n: usize) -> Vec<usize> {
        self.view_in(start, n, &|_| false)
    }

    /// As `view`, with the pages `alone` says stand alone never paired.
    pub fn view_in(self, start: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> Vec<usize> {
        if start >= n {
            return Vec::new();
        }
        if self.pairs(self.two(), start, n, alone) { vec![start, start + 1] } else { vec![start] }
    }

    /// Whether it shows two pages side by side, one spread at a time.
    fn two(self) -> bool {
        self.spread && !self.vertical
    }

    /// The first page of each row of a vertical column of `n` pages. That is
    /// every page, or with `spread` every second one (after the cover, alone).
    #[cfg(test)]
    pub fn rows(self, n: usize) -> Vec<usize> {
        self.rows_in(n, &|_| false).to_vec()
    }

    /// As `rows`, with the pages `alone` says stand alone in rows of their own.
    pub fn rows_in(self, n: usize, alone: &dyn Fn(usize) -> bool) -> Rows {
        if !self.spread {
            return Rows::Each(n);
        }
        let mut rows = Vec::new();
        let mut s = 0;
        while s < n {
            rows.push(s);
            s += if self.pairs(true, s, n, alone) { 2 } else { 1 };
        }
        Rows::From(rows)
    }

    /// The pages of the column's row starting at `start`, left to right on
    /// screen (the later page on the left when right to left).
    #[cfg(test)]
    fn row_pages(self, start: usize, n: usize) -> Vec<usize> {
        self.row_pages_in(start, n, &|_| false)
    }

    /// The pages shown from `start` (the first page of a view), in the order
    /// they are drawn. They are a row of the column in vertical scroll,
    /// otherwise a spread or one page.
    pub fn shown_pages(self, start: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> Vec<usize> {
        if self.vertical { self.row_pages_in(start, n, alone) } else { self.view_in(start, n, alone) }
    }

    /// As `row_pages`, with the pages `alone` says stand alone never paired.
    pub fn row_pages_in(self, start: usize, n: usize, alone: &dyn Fn(usize) -> bool) -> Vec<usize> {
        if self.pairs(self.spread, start, n, alone) {
            if self.rtl { vec![start + 1, start] } else { vec![start, start + 1] }
        } else {
            vec![start]
        }
    }

    /// Where the view `delta` views away from the one starting at `start`
    /// starts, or None past either end.
    #[cfg(test)]
    pub fn step(self, start: usize, delta: isize, n: usize) -> Option<usize> {
        self.step_in(start, delta, n, &|_| false)
    }

    /// As `step`, with the pages `alone` says stand alone never paired.
    pub fn step_in(self, start: usize, delta: isize, n: usize, alone: &dyn Fn(usize) -> bool) -> Option<usize> {
        let mut s = self.view_start_in(start, alone);
        for _ in 0..delta.unsigned_abs() {
            s = if delta > 0 {
                let next = s + self.view_in(s, n, alone).len();
                (next < n).then_some(next)?
            } else {
                (s > 0).then(|| self.view_start_in(s - 1, alone))?
            };
        }
        Some(s)
    }
}

/// The most pixels a spread joined from pages may have (256 MB of BGRA).
const MAX_JOINED_PIXELS: u64 = 64 << 20;

/// Width and height of pages of `sizes` joined side by side at a common
/// height. That is the tallest page's, or less when the spread would pass
/// `MAX_JOINED_PIXELS` (a long banner beside a tall page).
fn joined_size(sizes: &[(u32, u32)]) -> (u32, u32) {
    let tallest = sizes.iter().map(|s| s.1).max().unwrap_or(1).max(1);
    // Width per pixel of height, summed over the pages.
    let ratio: f64 = sizes.iter().map(|&(pw, ph)| f64::from(pw) / f64::from(ph.max(1))).sum::<f64>().max(1e-9);
    let fits = (MAX_JOINED_PIXELS as f64 / ratio).sqrt().floor() as u32;
    let width_at = |h: u32| {
        sizes
            .iter()
            .map(|&(pw, ph)| ((u64::from(pw) * u64::from(h)) / u64::from(ph.max(1))).clamp(1, u64::from(u32::MAX)))
            .sum::<u64>()
    };
    // Each page is at least a pixel wide, which the ratio leaves out, so
    // the height comes down until the rounded widths fit too.
    let mut h = tallest.min(fits.max(1));
    while h > 1 && width_at(h) * u64::from(h) > MAX_JOINED_PIXELS {
        h -= 1;
    }
    (width_at(h).min(u64::from(u32::MAX)) as u32, h)
}

/// Puts `pages` side by side at a common height, in reading order: left to
/// right, or right to left when `rtl`.
pub fn join_pages(mut pages: Vec<crate::pixels::Bgra>, rtl: bool) -> crate::pixels::Bgra {
    if pages.len() == 1 {
        return pages.pop().unwrap_or_else(|| crate::pixels::Bgra { width: 1, height: 1, pixels: vec![0; 4] });
    }
    if rtl {
        pages.reverse();
    }
    let sizes: Vec<(u32, u32)> = pages.iter().map(|p| (p.width, p.height)).collect();
    let h = joined_size(&sizes).1;
    // Scale each page to the common height.
    let pages: Vec<crate::pixels::Bgra> = pages
        .into_iter()
        .map(|p| {
            if p.height == h {
                return p;
            }
            let w = ((u64::from(p.width) * u64::from(h)) / u64::from(p.height.max(1))).max(1) as u32;
            crate::resize::cut(&p, [0.0, 0.0, 1.0, 1.0], (w, h), false).unwrap_or(p)
        })
        .collect();
    let w: u32 = pages.iter().map(|p| p.width).sum();
    let mut pixels = vec![0u8; w as usize * h as usize * 4];
    let mut x0 = 0usize;
    for p in &pages {
        let (pw, ph) = (p.width as usize, p.height as usize);
        for y in 0..ph.min(h as usize) {
            let dst = (y * w as usize + x0) * 4;
            pixels[dst..dst + pw * 4].copy_from_slice(&p.pixels[y * pw * 4..(y + 1) * pw * 4]);
        }
        x0 += pw;
    }
    crate::pixels::Bgra { width: w, height: h, pixels }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_dir::TempDir;
    use std::io::Write;

    #[test]
    fn wide_pages_split_into_halves_in_reading_order() {
        let pages: Vec<String> = ["p1.jpg", "p2.jpg", "sub/p3.png"].iter().map(|s| s.to_string()).collect();
        let wide = [false, true, true];
        let (split, still_wide, orig) = split_wide(&pages, &wide, true);
        assert_eq!(split, ["p1.jpg", "#right/p2.jpg", "#left/p2.jpg", "#right/sub/p3.png", "#left/sub/p3.png"]);
        assert_eq!(still_wide, [false; 5]);
        assert_eq!(orig, [0, 1, 1, 2, 2]);
        let (split, _, _) = split_wide(&pages, &wide, false);
        assert_eq!(&split[1..3], ["#left/p2.jpg", "#right/p2.jpg"]);
        assert_eq!(half_of("#left/sub/p3.png"), Some((false, "sub/p3.png")));
        assert_eq!(half_of("#right/p2.jpg"), Some((true, "p2.jpg")));
        assert_eq!(half_of("sub/p3.png"), None);
        assert_eq!(half_of("p1.jpg"), None);
        // Nothing wide: the list as it was.
        let (same, w, orig) = split_wide(&pages, &[false; 3], true);
        assert_eq!((same, w, orig), (pages, vec![false; 3], vec![0, 1, 2]));
    }

    /// Whether this process has `path` open.
    #[cfg(unix)]
    fn held_open(path: &Path) -> bool {
        use std::os::unix::fs::MetadataExt;
        let md = std::fs::metadata(path).unwrap();
        std::fs::read_dir("/dev/fd").unwrap().flatten().any(|fd| {
            // macOS reports another device for a stat of the entry itself.
            std::fs::File::open(fd.path())
                .and_then(|f| f.metadata())
                .is_ok_and(|m| (m.dev(), m.ino()) == (md.dev(), md.ino()))
        })
    }

    /// The one-page book `name` in `d`, opened now, as the cache holds it.
    #[cfg(unix)]
    fn opened_now(d: &Path, name: &str) -> (std::path::PathBuf, Vec<Opened>) {
        let book = d.join(name);
        zip_of(&book, &[("01.pgm", b"P5\n1 1\n255\n\x80")]);
        let archive = std::sync::Arc::new(std::sync::Mutex::new(Archive::open(&book).unwrap()));
        let key = (book.clone(), 0, None, String::new());
        (book, vec![Opened { key, archive, read: Instant::now(), others: Vec::new() }])
    }

    /// A drive with a book open on it cannot be ejected.
    #[cfg(unix)]
    #[test]
    fn a_book_not_read_for_a_while_is_closed() {
        let d = dir();
        let (book, mut open) = opened_now(&d, "idle.cbz");
        assert!(held_open(&book));
        drop(take_unused(&mut open, Instant::now() + KEEP_OPEN + Duration::from_secs(1), &[]));
        assert!(!held_open(&book));
    }

    /// Its next pages are read while it is on screen.
    #[cfg(unix)]
    #[test]
    fn a_book_on_screen_stays_open() {
        let d = dir();
        let (book, mut open) = opened_now(&d, "shown.cbz");
        drop(take_unused(&mut open, Instant::now() + KEEP_OPEN + Duration::from_secs(1), std::slice::from_ref(&book)));
        assert!(held_open(&book));
    }

    #[test]
    fn regression_pages_stored_with_backslashes_read() {
        let d = dir();
        // Some Windows packers store the folder in a name with `\`.
        let book = d.join("old.cbz");
        zip_of(&book, &[("chapter\\01.pgm", b"P5\n1 1\n255\n\x80"), ("chapter\\02.pgm", b"P5\n1 1\n255\n\x40")]);
        let pages = pages(&book).unwrap();
        assert_eq!(pages.len(), 2);
        for page in &pages {
            assert!(read(&book.join(page)).is_ok(), "{page} reads");
        }
    }

    #[test]
    fn a_half_page_reads_and_decodes_as_its_half() {
        let d = dir();
        // 200 x 100: red on the left, blue on the right.
        let mut img = image::RgbImage::from_pixel(200, 100, image::Rgb([220, 20, 20]));
        for y in 0..100 {
            for x in 100..200 {
                img.put_pixel(x, y, image::Rgb([20, 20, 220]));
            }
        }
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let book = d.join("w.cbz");
        zip_of(&book, &[("p.png", &png)]);
        assert_eq!(read(&book.join("#left/p.png")).unwrap(), png, "the half reads the page");
        let entry = crate::media::entry(book.clone(), || std::fs::metadata(&book).ok()).unwrap();
        for (half, blue) in [("#left/p.png", false), ("#right/p.png", true)] {
            let dec = crate::thumb::decode_image(&page_entry(&entry, half), 1000).unwrap();
            assert_eq!(((dec.image.width, dec.image.height), dec.full), ((100, 100), (100, 100)), "{half}");
            // BGRA: blue first.
            assert_eq!(dec.image.pixels[0] > 200, blue, "{half}");
        }
    }

    #[test]
    fn netpbm_pages_are_pages_of_a_book() {
        let d = dir();
        // A 2 x 1 PPM: red, then green.
        let ppm = b"P6\n2 1\n255\n\xff\x00\x00\x00\xff\x00".to_vec();
        let book = d.join("n.cbz");
        zip_of(&book, &[("01.ppm", &ppm), ("02.pgm", b"P5\n1 1\n255\n\x80")]);
        assert_eq!(pages(&book).unwrap(), ["01.ppm", "02.pgm"]);
        let entry = crate::media::entry(book.clone(), || std::fs::metadata(&book).ok()).unwrap();
        let dec = crate::thumb::decode_image(&page_entry(&entry, "01.ppm"), 100).unwrap();
        assert_eq!(dec.full, (2, 1));
        // BGRA: the first pixel is red.
        assert_eq!(&dec.image.pixels[..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn pages_that_stand_alone_are_never_paired() {
        // A folder of pictures with a video at 1: 0 | 1 | 2-3 | 4.
        let two = Layout { spread: true, rtl: false, vertical: false, cover: false };
        let alone = |k: usize| k == 1;
        assert_eq!(two.view_in(0, 5, &alone), vec![0]);
        assert_eq!(two.view_in(1, 5, &alone), vec![1]);
        assert_eq!(two.view_in(2, 5, &alone), vec![2, 3]);
        assert_eq!(two.view_start_in(1, &alone), 1);
        assert_eq!(two.view_start_in(3, &alone), 2);
        assert_eq!(two.step_in(0, 1, 5, &alone), Some(1));
        assert_eq!(two.step_in(1, 1, 5, &alone), Some(2));
        assert_eq!(two.step_in(2, 1, 5, &alone), Some(4));
        assert_eq!(two.step_in(4, -1, 5, &alone), Some(2));
        assert_eq!(two.step_in(2, -1, 5, &alone), Some(1));
        // The same rows in a column.
        let column = Layout { vertical: true, ..two };
        assert_eq!(column.rows_in(5, &alone).to_vec(), vec![0, 1, 2, 4]);
        assert_eq!(column.row_pages_in(2, 5, &alone), vec![2, 3]);
        assert_eq!(column.row_pages_in(0, 5, &alone), vec![0]);
    }

    /// A picture `w` x `h` in `format`.
    fn picture(w: u32, h: u32, format: image::ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(w, h, image::Rgb([200, 100, 50])).write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    /// The pages wider than tall are found from their first bytes, turned
    /// upright first. A phone photo stored wide with orientation 6 is tall.
    #[test]
    fn wide_pages_are_found_turned_upright() {
        let dir = dir();
        let wide = picture(80, 40, image::ImageFormat::Png);
        let tall = picture(40, 80, image::ImageFormat::Jpeg);
        // A wide JPEG with an EXIF block saying "turn a quarter" (6) after
        // its start: the APP1 segment of orient's test JPEG.
        let exif = crate::orient::tests::exif_jpeg(6, true);
        let mut turned = picture(80, 40, image::ImageFormat::Jpeg);
        turned.splice(2..2, exif[8..exif.len() - 6].iter().copied());
        let path = dir.join("b.cbz");
        zip_of(&path, &[("1.jpg", &tall), ("2.png", &wide), ("3.jpg", &turned), ("4.jpg", &tall)]);
        let pages = pages(&path).unwrap();
        assert_eq!(wide_pages(&path, &pages, usize::MAX), (vec![false, true, false, false], None));
        // A PNG can say it is turned, too.
        let path = dir.join("turned.cbz");
        zip_of(&path, &[("1.png", &crate::orient::tests::turned_png(80, 40)), ("2.png", &wide)]);
        assert_eq!(wide_pages(&path, &pages_of(&path), usize::MAX), (vec![false, true], None));
        // A PDF's pages from their boxes, nothing drawn.
        let pdf = dir.join("b.pdf");
        pdf_sized(&pdf, 2, (200, 100));
        assert_eq!(wide_pages(&pdf, &pages_of(&pdf), usize::MAX), (vec![true, true], None));
        // Inside a RAR, read whole.
        let rar = dir.join("b.cbr");
        rar_of(&rar, &[("1.png", &wide), ("2.jpg", &tall)]);
        assert_eq!(wide_pages(&rar, &pages_of(&rar), usize::MAX), (vec![true, false], None));
        // A size past the first 256 KiB (big APP segments before it): the
        // whole page is read.
        let mut padded = picture(80, 40, image::ImageFormat::Jpeg);
        for _ in 0..6 {
            let mut seg = vec![0xFF, 0xEF, 0xFF, 0xFF];
            seg.resize(0xFFFF + 2, 0);
            padded.splice(2..2, seg);
        }
        assert!(padded.len() > 256 << 10);
        // A PDF inside: its pages' boxes, nothing drawn.
        let inner = dir.join("in.pdf");
        pdf_sized(&inner, 1, (200, 100));
        let inner = std::fs::read(&inner).unwrap();
        let mixed = dir.join("m.cbz");
        zip_of(&mixed, &[("1.jpg", &padded), ("2.pdf", &inner), ("3.jpg", &tall)]);
        assert_eq!(wide_pages(&mixed, &pages_of(&mixed), usize::MAX), (vec![true, true, false], None));
        // The rest read after the first page: the same; told to stop, none.
        let pages = pages_of(&mixed);
        assert_eq!(wide_pages_rest(&mixed, &pages, &[true], &|| true), Some(vec![true, true, false]));
        assert_eq!(wide_pages_rest(&mixed, &pages, &[true], &|| false), None);
    }

    fn pages_of(path: &Path) -> Vec<String> {
        pages(path).unwrap()
    }

    /// A wide page (two printed pages scanned as one) stands alone, and the
    /// pages after it pair from the next one on.
    ///
    /// That is 0 | 1-2 | 3 (wide) | 4-5 | 6-7, where pairing by odd and even
    /// would give 4 alone and 5-6.
    #[test]
    fn pairing_starts_again_after_a_page_alone() {
        let comic = Layout { spread: true, rtl: true, vertical: false, cover: true };
        let wide = |k: usize| k == 3;
        let starts: Vec<usize> = (0..8).map(|p| comic.view_start_in(p, &wide)).collect();
        assert_eq!(starts, vec![0, 1, 1, 3, 4, 4, 6, 6]);
        assert_eq!(comic.view_in(4, 8, &wide), vec![4, 5]);
        assert_eq!(comic.step_in(3, 1, 8, &wide), Some(4));
        assert_eq!(comic.step_in(4, -1, 8, &wide), Some(3));
        assert_eq!(comic.step_in(6, -2, 8, &wide), Some(3));
        let column = Layout { vertical: true, ..comic };
        assert_eq!(column.rows_in(8, &wide).to_vec(), vec![0, 1, 3, 4, 6]);
        assert_eq!(column.row_pages_in(4, 8, &wide), vec![5, 4]);
        // A shifted page (marked to stand alone) moves the pairs after it.
        let shifted = |k: usize| k == 1;
        let starts: Vec<usize> = (0..6).map(|p| comic.view_start_in(p, &shifted)).collect();
        assert_eq!(starts, vec![0, 1, 2, 2, 4, 4]);
    }

    /// A vertical column in a spread shows the cover alone, then two pages a
    /// row, the later one on the left when reading right to left.
    #[test]
    fn a_column_of_spreads_has_the_cover_alone_then_pairs() {
        let rtl = Layout { spread: true, rtl: true, vertical: true, cover: true };
        assert_eq!(rtl.rows(6), vec![0, 1, 3, 5]);
        assert_eq!(rtl.row_pages(0, 6), vec![0]);
        assert_eq!(rtl.row_pages(1, 6), vec![2, 1]);
        assert_eq!(Layout { rtl: false, ..rtl }.row_pages(1, 6), vec![1, 2]);
        assert_eq!(rtl.row_pages(5, 6), vec![5], "a last odd page alone");
        let one = Layout { spread: false, ..rtl };
        assert_eq!(one.rows(4), vec![0, 1, 2, 3]);
        assert!(matches!(one.rows_in(4, &|_| false), Rows::Each(4)), "counted, not listed");
        for (rows, n) in [(one.rows_in(0, &|_| false), 0), (one.rows_in(4, &|_| false), 4)] {
            assert_eq!((rows.len(), rows.start(9), rows.holding(9)), (n, 0, n.max(1) - 1));
        }
        // Two pages without a cover: paired from the first page on.
        let pairs = Layout { cover: false, ..rtl };
        assert_eq!(pairs.rows(5), vec![0, 2, 4]);
        assert_eq!(pairs.row_pages(0, 5), vec![1, 0]);
        let flat = Layout { vertical: false, ..pairs };
        assert_eq!(flat.view_start(1), 0);
        assert_eq!(flat.view(0, 5), vec![0, 1]);
        assert_eq!(flat.view(4, 5), vec![4], "a last odd page alone");
        // Saved before the cover was a choice: the cover stays alone.
        assert!(Layout::from_bits(Layout { cover: true, ..flat }.to_bits() & 7).cover);
        assert_eq!(Layout::from_bits(pairs.to_bits()), pairs);
        assert_eq!(one.row_pages(2, 4), vec![2]);
    }

    /// A ZIP holding `files` (name, bytes), stored without compression.
    pub fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in files {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    /// A ZIP whose names are the bytes given, stored without the mark that
    /// says they are UTF-8, as older packers do.
    fn zip_of_raw(path: &Path, files: &[(&[u8], &[u8])]) {
        // Written with ASCII names of the same length, put in place after:
        // once before each file and once in the directory at the end.
        let stand_in = |k: usize, len: usize| char::from(b'A' + k as u8).to_string().repeat(len);
        let names: Vec<String> = files.iter().enumerate().map(|(k, (n, _))| stand_in(k, n.len())).collect();
        let files_in: Vec<(&str, &[u8])> = names.iter().zip(files).map(|(n, (_, d))| (n.as_str(), *d)).collect();
        zip_of(path, &files_in);
        let mut data = std::fs::read(path).unwrap();
        for (stand_in, (name, _)) in names.iter().zip(files) {
            let at: Vec<usize> = (0..data.len()).filter(|&i| data[i..].starts_with(stand_in.as_bytes())).collect();
            assert_eq!(at.len(), 2, "{stand_in}");
            for i in at {
                data[i..i + name.len()].copy_from_slice(name);
            }
        }
        std::fs::write(path, data).unwrap();
    }

    /// A RAR 5 archive holding `files`.
    pub fn rar_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50);
        for (name, data) in files {
            b.add_bytes(name.as_bytes().to_vec(), data.to_vec(), None, None).unwrap();
        }
        b.write_to_path(path, None).unwrap();
    }

    /// A 7z archive holding `files`.
    pub fn sevenz_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut w = sevenz_rust2::ArchiveWriter::create(path).unwrap();
        for (name, data) in files {
            w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(*data)).unwrap();
        }
        w.finish().unwrap();
    }

    /// A solid 7z of `n` pages of `size` bytes, all tall but the last, which is
    /// wide.
    pub fn solid_book(name: &str, n: usize, size: usize) -> (TempDir, std::path::PathBuf) {
        let dir = TempDir::new(name);
        let path = dir.join("solid.cb7");
        let pages: Vec<(String, Vec<u8>)> = (0..n)
            .map(|k| {
                // Each of its own gray, to tell them apart on screen.
                let size_of = if k + 1 == n { (30, 20) } else { (20, 30) };
                let mut page = png_in(size_of, (k * 40) as u8);
                page.resize(size, k as u8);
                (format!("{k:02}.png"), page)
            })
            .collect();
        let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
        let entries = pages.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
        let readers = pages.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
        w.push_archive_entries(entries, readers).unwrap();
        w.finish().unwrap();
        (dir, path)
    }

    fn png_of(size: (u32, u32)) -> Vec<u8> {
        png_in(size, 0)
    }

    fn png_in((w, h): (u32, u32), gray: u8) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbImage::from_pixel(w, h, image::Rgb([gray; 3]))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// A large solid 7z opens on the pages the cover's read gives, and the rest
    /// are read later. It was decoded whole before its cover showed.
    #[test]
    fn a_large_solid_7z_opens_on_its_first_pages() {
        use crate::archive::BLOCK_PASSES;
        let (_dir, path) = solid_book("solid-open", 20, 200 << 10);
        let list = pages(&path).unwrap();
        assert_eq!(list.len(), 20);
        // Held, as the tests beside this one open other books.
        hold(&path, || {
            BLOCK_PASSES.set(0);
            let (wide, unread) = wide_pages(&path, &list, usize::MAX);
            assert_eq!((BLOCK_PASSES.get(), unread), (1, Some(5)));
            let wide = wide_pages_rest(&path, &list, &wide[..5], &|| true).unwrap();
            assert_eq!(wide.iter().position(|&w| w), Some(19));
            assert_eq!(BLOCK_PASSES.get(), 1, "all in one go");
        });
        // A small one is read whole when all its sizes are asked for.
        let (_small, path) = solid_book("solid-small", 20, 20 << 10);
        assert_eq!(wide_pages(&path, &pages(&path).unwrap(), usize::MAX).1, None);
    }

    /// The first page of a large solid 7z shows without waiting for the pages
    /// after it.
    ///
    /// Reading which of its pages are wide decodes all of it, which starts as
    /// the book opens. The first page waited for all of that, 6 s in a 175 MB
    /// book.
    #[test]
    fn a_page_of_a_solid_7z_does_not_wait_for_those_after_it() {
        let (_dir, path) = solid_book("solid-waits", 20, 200 << 10);
        let list = pages(&path).unwrap();
        hold(&path, || {
            // The decoder is held after the first page: opening the book
            // must not wait for the second.
            let (go, held) = std::sync::mpsc::channel();
            crate::archive::PAUSE.set(Some(held));
            let (wide, unread) = wide_pages(&path, &list, 1);
            assert_eq!(unread, Some(1));
            std::thread::scope(|s| {
                let rest = s.spawn(|| wide_pages_rest(&path, &list, &wide[..1], &|| true));
                assert!(read_page(&path, &list[0], PageSize::Viewer).is_ok());
                assert!(!rest.is_finished());
                go.send(()).unwrap();
                assert_eq!(rest.join().unwrap().unwrap().iter().position(|&w| w), Some(19));
            });
        });
    }

    /// A solid 7z too large to keep decoded is gone through once to find its
    /// wide pages. It started over at its first file for each page, so 300
    /// pages took 300 passes.
    #[test]
    fn a_solid_7z_too_large_to_keep_is_gone_through_once() {
        use crate::archive::BLOCK_PASSES;
        let (_dir, path) = solid_book("solid-huge", 20, 500 << 10);
        let list = pages(&path).unwrap();
        BLOCK_PASSES.set(0);
        let (wide, unread) = wide_pages(&path, &list, usize::MAX);
        assert_eq!((BLOCK_PASSES.get(), unread), (1, Some(1)));
        let wide = wide_pages_rest(&path, &list, &wide[..1], &|| true).unwrap();
        assert_eq!(wide.iter().position(|&w| w), Some(19));
        assert_eq!(BLOCK_PASSES.get(), 2);
        // The book closed: it stops, before it decodes anything.
        BLOCK_PASSES.set(0);
        assert_eq!(wide_pages_rest(&path, &list, &wide[..1], &|| false), None);
        assert_eq!(BLOCK_PASSES.get(), 0);
    }

    /// How long the pages of a large book take: on from its start, far into it
    /// and back again.
    #[test]
    #[ignore = "a measurement, requires ROSIER_LARGE_BOOK"]
    fn time_of_a_large_book() {
        let path = std::path::PathBuf::from(std::env::var("ROSIER_LARGE_BOOK").unwrap());
        let list = pages(&path).unwrap();
        let last = list.len() - 1;
        let far = last * 4 / 5;
        assert!(last >= 20, "a book of more pages");
        let steps =
            [("start", vec![0, 1, 2, 3, 4]), ("far", vec![far, far + 1, far + 2, far + 1]), ("end", vec![last])];
        let back = [("back a few", vec![last - 10]), ("back far", vec![far / 4, far / 4 + 1])];
        hold(&path, || {
            for (what, turned) in steps.into_iter().chain(back) {
                for k in turned {
                    let from = Instant::now();
                    read_page(&path, &list[k], PageSize::Viewer).unwrap();
                    println!("{what}: page {k} {:.2} s", from.elapsed().as_secs_f64());
                }
            }
        });
        let from = Instant::now();
        wide_pages_rest(&path, &list, &[false], &|| true).unwrap();
        println!("wide pages: {:.1} s", from.elapsed().as_secs_f64());
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        println!("{}", status.lines().find(|l| l.starts_with("VmHWM")).unwrap_or_default());
    }

    /// Every page of a large book is the file it was packed from, read in an
    /// order that jumps about.
    #[test]
    #[ignore = "requires ROSIER_LARGE_BOOK and the folder of its pages, ROSIER_LARGE_PAGES"]
    fn a_large_book_reads_as_its_files() {
        let path = std::path::PathBuf::from(std::env::var("ROSIER_LARGE_BOOK").unwrap());
        let from = std::path::PathBuf::from(std::env::var("ROSIER_LARGE_PAGES").unwrap());
        let list = pages(&path).unwrap();
        hold(&path, || {
            // Runs of 40, the last of them first, and back in every other one.
            for (n, run) in list.chunks(40).enumerate().rev() {
                let mut run = run.to_vec();
                if n % 2 == 0 {
                    run.reverse();
                }
                for name in run {
                    let page = read_page(&path, &name, PageSize::Viewer).unwrap().into_bytes();
                    assert!(page == std::fs::read(from.join(&name)).unwrap(), "{name}");
                }
            }
        });
    }

    /// A TAR archive holding `files`.
    pub fn tar_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut b = tar::Builder::new(File::create(path).unwrap());
        for (name, data) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            b.append_data(&mut h, name, *data).unwrap();
        }
        b.finish().unwrap();
    }

    /// A TAR holding `files` under their names as given, which the `tar`
    /// crate's own writer cleans or refuses.
    ///
    /// A name ending in "/" is a folder. A name longer than 100 bytes goes in a
    /// PAX record, as bsdtar writes it.
    fn tar_raw(path: &Path, files: &[(&[u8], &[u8])]) {
        let mut b = tar::Builder::new(File::create(path).unwrap());
        for (name, data) in files {
            if name.len() > 100 {
                b.append_pax_extensions([("path", *name)]).unwrap();
            }
            let mut h = tar::Header::new_ustar();
            let n = name.len().min(100);
            h.as_old_mut().name[..n].copy_from_slice(&name[..n]);
            let folder = name.ends_with(b"/");
            h.set_entry_type(if folder { tar::EntryType::Directory } else { tar::EntryType::Regular });
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            b.append(&h, *data).unwrap();
        }
        b.finish().unwrap();
    }

    /// The pages alone in an EPUB, and whether the first is, as the sides of its
    /// pages say. `sides` has one letter for each, "-" for none.
    #[test]
    fn an_epub_says_which_pages_stand_alone() {
        // A capital letter is a place with no picture.
        let settled = |rtl: Option<bool>, sides: &str, wide: &[usize]| {
            let mut pages = 0;
            let mut places = Vec::new();
            for c in sides.chars() {
                let side = match c.to_ascii_lowercase() {
                    'l' => Some(Side::Left),
                    'r' => Some(Side::Right),
                    'c' => Some(Side::Center),
                    _ => None,
                };
                places.push(((!c.is_uppercase()).then_some(pages), side));
                pages += usize::from(!c.is_uppercase());
            }
            let mut says =
                Spine { pages: vec![String::new(); pages], places, rtl, docs: Vec::new(), table: None }.says();
            says.settle(&(0..pages).map(|k| wide.contains(&k)).collect::<Vec<_>>());
            (says.cover, says.alone.iter().copied().collect::<Vec<_>>())
        };
        let says = |rtl: Option<bool>, sides: &str| settled(rtl, sides, &[]);
        assert_eq!(settled(Some(true), "crlrlrl", &[1]), (Some(true), vec![1, 2]), "a wide page leaves the rest");
        assert_eq!(says(Some(true), "crL-l"), (Some(true), vec![1]), "beside a blank page");
        assert_eq!(says(Some(true), "-----"), (None, vec![]), "nothing said");
        // Right to left, a spread starts on the right.
        assert_eq!(says(Some(true), "crlrl"), (Some(true), vec![]));
        assert_eq!(says(Some(true), "rlrl"), (Some(false), vec![]), "no cover");
        assert_eq!(says(Some(true), "lrlcrl"), (Some(true), vec![3]), "a page of two in the middle");
        assert_eq!(says(Some(true), "lrrl"), (Some(true), vec![1]), "a page left blank");
        assert_eq!(says(None, "rlrl"), (Some(true), vec![3]), "left to right with none said");
        assert_eq!(says(Some(false), "-rlr"), (Some(false), vec![]), "the first with the second beside it");
        assert_eq!(says(Some(false), "--c--"), (Some(true), vec![1, 2]));
        assert_eq!(says(Some(true), ""), (None, vec![]));
    }

    /// An EPUB's package and a PDF's catalog say how the book is read.
    #[test]
    fn an_epub_and_a_pdf_say_their_direction() {
        let dir = TempDir::new("says");
        // Each has a name of its own. Written over within a tick of the clock, a
        // book of the same size passes for the one open already.
        let container = br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#;
        for (direction, want) in [("rtl", true), ("ltr", false), ("default", false)] {
            let opf = format!(
                r#"<package><manifest><item id="a" href="a.jpg"/><item id="b" href="b.jpg"/><item id="c" href="c.jpg"/></manifest>
                <spine page-progression-direction="{direction}"><itemref idref="a" properties="rendition:page-spread-center"/>
                <itemref idref="b" properties="page-spread-right"/><itemref idref="c" linear="yes" properties="x page-spread-left"/></spine></package>"#
            );
            let files: [(&str, &[u8]); 5] =
                [(CONTAINER, container), ("c.opf", opf.as_bytes()), ("a.jpg", b"A"), ("b.jpg", b"B"), ("c.jpg", b"C")];
            let epub = dir.join(format!("{direction}.epub"));
            zip_of(&epub, &files);
            let says = super::says(&epub, None);
            assert_eq!((says.rtl, says.cover), (Some(want), Some(true)), "{direction}");
            // Left to right, the one on the right has nothing on its left.
            assert_eq!(says.alone.len(), if want { 0 } else { 2 }, "{direction}");
        }
        let pdf = dir.join("a.pdf");
        pdf_of(&pdf, 2);
        assert_eq!(super::says(&pdf, None), Says::default());
        for (direction, want) in [("R2L", true), ("L2R", false)] {
            let pdf = dir.join(format!("{direction}.pdf"));
            pdf_saying(&pdf, 2, (100, 50), &format!("/ViewerPreferences << /Direction /{direction} >>"));
            assert_eq!(super::says(&pdf, None).rtl, Some(want), "{direction}");
        }
    }

    /// A PDF of `pages` pages, each 100 x 50 pt, red with "rosier" on it.
    pub fn pdf_of(path: &Path, pages: usize) {
        pdf_sized(path, pages, (100, 50));
    }

    /// A PDF of `pages` pages, each `size` pt, red with "rosier" on it.
    pub fn pdf_sized(path: &Path, pages: usize, size: (u32, u32)) {
        pdf_saying(path, pages, size, "");
    }

    /// The same with `more` in its catalog.
    fn pdf_saying(path: &Path, pages: usize, size: (u32, u32), more: &str) {
        pdf_with(path, pages, size, more, &[]);
    }

    /// The same with the objects `extra` too, numbered on from the last page's,
    /// which is `3 + pages`. The first page is object 4.
    pub fn pdf_with(path: &Path, pages: usize, size: (u32, u32), more: &str, extra: &[&str]) {
        let (w, h) = size;
        let mut objs: Vec<String> = vec![
            format!("<< /Type /Catalog /Pages 2 0 R {more} >>"),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {pages} >>",
                (0..pages).map(|k| format!("{} 0 R", 4 + k)).collect::<Vec<_>>().join(" ")
            ),
            {
                // Red, with "rosier" in white across it.
                let body = format!("1 0 0 rg 0 0 {w} {h} re f 1 1 1 rg BT /F1 16 Tf 24 18 Td (rosier) Tj ET");
                format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len())
            },
        ];
        for _ in 0..pages {
            objs.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents 3 0 R \
                 /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>"
            ));
        }
        objs.extend(extra.iter().map(|o| o.to_string()));
        let mut out = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (k, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out += &format!("{} 0 obj\n{o}\nendobj\n", k + 1);
        }
        let xref = out.len();
        out += &format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
        for o in offsets {
            out += &format!("{o:010} 00000 n \n");
        }
        out += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1);
        std::fs::write(path, out).unwrap();
    }

    /// A PDF of ten pages whose outline goes to them in every way there is.
    pub fn pdf_with_contents(path: &Path) {
        let extra = [
            // 14: the outline. 15 to 19: its lines, the third inside the second.
            "<< /First 15 0 R /Last 19 0 R /Count 5 >>",
            "<< /Title (Cover) /Next 16 0 R /Dest [4 0 R /Fit] >>",
            "<< /Title <FEFF7B2C00318A71> /First 17 0 R /Next 18 0 R /A << /S /GoTo /D [6 0 R /XYZ 0 0 0] >> >>",
            "<< /Title (By name) /Dest (four) >>",
            "<< /Title (A site) /First 23 0 R /Next 19 0 R /A << /S /URI /URI (https://example.com) >> >>",
            // Its next is the first again.
            "<< /Title (Old name) /Next 15 0 R /Dest /nine >>",
            // 20: names, as a tree. 21: its leaf. 22: a place that is itself.
            "<< /Kids [21 0 R 20 0 R] >>",
            "<< /Names [(four) << /D [7 0 R /Fit] >> (none) [99 0 R /Fit] (ring) 22 0 R] >>",
            "<< /D 22 0 R >>",
            "<< /Title (Ring) /Dest (ring) >>",
        ];
        let more = "/Outlines 14 0 R /Names << /Dests 20 0 R >> /Dests << /nine [12 0 R /Fit] >>";
        pdf_with(path, 10, (60, 90), more, &extra);
    }

    #[test]
    fn a_pdf_gives_its_outline() {
        let dir = TempDir::new("outline");
        let pdf = dir.join("a.pdf");
        pdf_with_contents(&pdf);
        let found = contents(&pdf);
        let lines: Vec<_> = found.iter().map(|c| (c.title.as_str(), c.page, c.depth)).collect();
        assert_eq!(lines, [("Cover", 0, 0), ("第1話", 2, 0), ("By name", 3, 1), ("Old name", 8, 0)]);
        let plain = dir.join("b.pdf");
        pdf_of(&plain, 2);
        assert!(contents(&plain).is_empty());
    }

    #[test]
    fn an_epub_gives_its_table_of_contents() {
        let dir = TempDir::new("epubtoc");
        let container = br#"<container><rootfiles><rootfile full-path="O/c.opf"/></rootfiles></container>"#;
        let nav = br#"<html><body><nav epub:type="toc"><ol><li><a href="../t/p1.xhtml#x">One</a></li>
            <li><a href="../t/words.xhtml">Words</a></li><li><a href="../t/gone.xhtml">Gone</a></li></ol></nav></body></html>"#;
        let ncx = br#"<ncx><navMap><navPoint><navLabel><text>Old</text></navLabel><content src="t/p2.xhtml"/></navPoint></navMap></ncx>"#;
        // An NCX is one by what the manifest says, whatever its name.
        for (name, new, old, want) in [
            ("new", true, "toc.ncx", vec![("One", 0), ("Words", 1)]),
            ("old", false, "toc.ncx", vec![("Old", 1)]),
            ("named", false, "toc.xml", vec![("Old", 1)]),
        ] {
            let item = if new { r#"<item id="n" href="n/nav.xhtml" properties="nav"/>"# } else { "" };
            let opf = format!(
                r#"<package><manifest>{item}<item id="x" href="{old}" media-type="application/x-dtbncx+xml"/>
                <item id="a" href="t/p1.xhtml"/><item id="w" href="t/words.xhtml"/><item id="b" href="t/p2.xhtml"/></manifest>
                <spine toc="x"><itemref idref="a"/><itemref idref="w"/><itemref idref="b"/></spine></package>"#
            );
            let epub = dir.join(format!("{name}.epub"));
            zip_of(
                &epub,
                &[
                    (CONTAINER, container),
                    ("O/c.opf", opf.as_bytes()),
                    ("O/n/nav.xhtml", nav),
                    (&format!("O/{old}"), ncx),
                    ("O/t/p1.xhtml", br#"<img src="../i/1.jpg"/>"#),
                    ("O/t/words.xhtml", b"<p>Only words</p>"),
                    ("O/t/p2.xhtml", br#"<img src="../i/2.jpg"/>"#),
                    ("O/i/1.jpg", b"1"),
                    ("O/i/2.jpg", b"2"),
                ],
            );
            let found = contents(&epub);
            let lines: Vec<_> = found.iter().map(|c| (c.title.as_str(), c.page)).collect();
            assert_eq!(lines, want, "{name}");
        }
        let zip = dir.join("a.cbz");
        zip_of(&zip, &[("1.jpg", b"1")]);
        assert!(contents(&zip).is_empty());
    }

    #[test]
    fn rar_7z_tar_and_pdf_books_give_their_pages() {
        let d = dir();
        let files: &[(&str, &[u8])] = &[("p10.jpg", b"x"), ("p2.jpg", b"y"), ("notes.txt", b"z"), ("sub/p1.png", b"v")];
        let rar = d.join("vol.cbr");
        rar_of(&rar, files);
        let sz = d.join("vol.cb7");
        sevenz_of(&sz, files);
        let tar = d.join("vol.cbt");
        tar_of(&tar, files);
        for p in [&rar, &sz, &tar] {
            assert_eq!(pages(p).unwrap(), ["p2.jpg", "p10.jpg", "sub/p1.png"], "{}", p.display());
            assert_eq!(read(&p.join("p10.jpg")).unwrap(), b"x", "{}", p.display());
            assert_eq!(read(&p.join("sub/p1.png")).unwrap(), b"v", "{}", p.display());
            assert!(read(&p.join("missing.jpg")).is_err());
        }
        // A .cbr that is a ZIP inside, as many are: read by what it is.
        let zip_cbr = d.join("zip.cbr");
        zip_of(&zip_cbr, &[("a.jpg", b"a")]);
        assert_eq!(pages(&zip_cbr).unwrap(), ["a.jpg"]);
        // A PDF's pages are drawn: red, as wide as twice their height.
        let pdf = d.join("doc.pdf");
        pdf_of(&pdf, 3);
        assert_eq!(pages(&pdf).unwrap(), ["0001.bmp", "0002.bmp", "0003.bmp"]);
        let page = image::load_from_memory(&read(&pdf.join("0002.bmp")).unwrap()).unwrap().to_rgb8();
        assert_eq!((page.width(), page.height()), (800, 400), "at most 8 times its size in points");
        assert_eq!(page.get_pixel(400, 200).0, [255, 0, 0]);
        assert!(read(&pdf.join("0004.bmp")).is_err());
    }

    /// A PDF page read for a tile is drawn at the tile's size, not at the
    /// viewer's 2400 px, where a vector page took about 14 times the pixels.
    #[test]
    fn a_pdf_page_for_a_tile_is_drawn_at_the_tile_size() {
        let dir = dir();
        let pdf = dir.join("comic.pdf");
        pdf_sized(&pdf, 1, (100, 150));
        let page = pdf.join("0001.bmp");
        let size = |p: Picture| match p {
            Picture::Rendered(px) => (u32::from(px.width()), u32::from(px.height())),
            Picture::Encoded(_) => panic!("a drawn page"),
        };
        let (w, h) = size(read_picture_at(&page, PageSize::Short(129)).unwrap());
        assert!((129..=131).contains(&w.min(h)), "tile page {w}x{h}");
        let (w, h) = size(read_picture_at(&page, PageSize::Viewer).unwrap());
        // The viewer's size: the 2400 px long side, here held to 8 times
        // this small page.
        assert!(w.min(h) >= 4 * 129, "viewer page {w}x{h}");
        // Zoomed in, as large as asked, but never smaller than for the
        // viewer and no larger than a GPU takes.
        let long = |l| size(read_picture_at(&page, PageSize::Long(l)).unwrap()).1;
        assert!((2999..=3001).contains(&long(3000)), "{}", long(3000));
        assert_eq!(long(100), h);
        assert!(long(60_000) <= 16384);
    }

    /// A tile reads a book's page list and its cover from one opening,
    /// even when other books push it out of the open ones between the two
    /// (28 thumbnail workers share 4 places on a 32-thread PC).
    #[test]
    fn a_held_book_is_not_opened_again_when_pushed_out() {
        let dir = dir();
        let book = dir.join("comic.cbz");
        zip_of(&book, &[("1.jpg", b"one"), ("2.jpg", b"two")]);
        let before = OPENS.get();
        let cover = hold(&book, || {
            let pages = pages(&book).unwrap();
            // Other books take every place meanwhile.
            OPEN.lock().unwrap().clear();
            read(&book.join(&pages[0])).unwrap()
        });
        assert_eq!(cover, b"one");
        assert_eq!(OPENS.get() - before, 1, "opened once");
    }

    /// A panic inside `hold` lets the book go. A thumbnail worker lives on past
    /// a panic caught around it, and kept the book open until it ended (a
    /// removable drive could not be ejected).
    #[test]
    fn a_panic_inside_hold_lets_the_book_go() {
        let dir = dir();
        let book = dir.join("comic.cbz");
        zip_of(&book, &[("1.jpg", b"one")]);
        let caught = std::panic::catch_unwind(|| hold(&book, || panic!("a decoder broke")));
        assert!(caught.is_err());
        assert!(HELD.with(|h| h.borrow().is_none()), "the book is let go");
    }

    /// A PDF page a tile flips through is drawn near the tile's size, as its
    /// cover is. Drawn for the viewer it took about 14 times the pixels.
    #[test]
    fn a_pdf_page_flipped_in_a_tile_is_drawn_near_its_size() {
        use crate::archive::PDF_PIXELS;
        let dir = dir();
        let pdf = dir.join("comic.pdf");
        pdf_sized(&pdf, 2, (300, 450));
        let book = crate::library::tests::entry(1, pdf.to_str().unwrap(), crate::media::Kind::Book, 0, 0);
        let page = page_entry(&book, "0002.bmp");
        let drawn = |f: &dyn Fn() -> crate::thumb::Decoded| {
            let before = PDF_PIXELS.get();
            let d = f();
            (PDF_PIXELS.get() - before, d.image.width.max(d.image.height))
        };
        let (tile, long) = drawn(&|| crate::thumb::decode_first_for_tile(&page, 192).unwrap());
        assert!(long <= 192);
        assert!(tile <= 192 * 288 * 3, "a tile's page drew {tile} pixels");
        let (viewer, _) = drawn(&|| crate::thumb::decode_first(&page, 192).unwrap());
        assert!(viewer > tile * 10, "the viewer's page drew {viewer} pixels, the tile's {tile}");
    }

    /// Page names a packer wrote from the root ("/p1.jpg") or a drive
    /// ("C:/x/p2.jpg"), or with both separators, stay inside the book.
    ///
    /// The book's path joined with "/p1.jpg" was "/p1.jpg", a file of the
    /// computer's own read as the page.
    #[test]
    fn pages_named_from_the_root_or_a_drive_stay_in_the_book() {
        let dir = dir();
        let book = dir.join("comic.cbz");
        zip_of(
            &book,
            &[("/p1.jpg", b"one"), ("C:/x/p2.jpg", b"two"), ("a\\b/p3.jpg", b"three"), ("../up.jpg", b"out")],
        );
        let names = pages(&book).unwrap();
        assert_eq!(names, ["a/b/p3.jpg", "p1.jpg", "x/p2.jpg"]);
        for (name, data) in names.iter().zip([&b"three"[..], b"one", b"two"]) {
            let page = book.join(name);
            assert!(page.starts_with(&book), "{name} inside the book");
            assert_eq!(read(&page).unwrap(), data, "{name}");
        }
    }

    /// Pages saved as .tiff, .jpe or .jfif are pages too. They were left out of
    /// the book without a word.
    #[test]
    fn pages_of_other_picture_extensions_are_listed() {
        let dir = dir();
        let book = dir.join("comic.cbz");
        zip_of(&book, &[("1.jpg", b"a"), ("2.tiff", b"b"), ("3.jpe", b"c"), ("4.jfif", b"d"), ("notes.txt", b"e")]);
        assert_eq!(pages(&book).unwrap(), ["1.jpg", "2.tiff", "3.jpe", "4.jfif"]);
    }

    #[test]
    fn pdf_viewer_and_cover_match_the_bmp_without_writing_it() {
        use crate::{archive::BMP_WRITES, media::Kind, thumb};
        let dir = dir();
        let pdf = dir.join("comic.pdf");
        pdf_of(&pdf, 2);
        let book = crate::library::tests::entry(1, pdf.to_str().unwrap(), Kind::Book, 0, 0);
        let page = page_entry(&book, "0002.bmp");
        let bmp = dir.join("reference.bmp");
        std::fs::write(&bmp, read(&page.path).unwrap()).unwrap();
        let reference = crate::library::tests::entry(2, bmp.to_str().unwrap(), Kind::Image, 0, 0);
        let expected = thumb::decode_first(&reference, 317).unwrap();
        let tile = thumb::make(&reference, 129).unwrap();
        let writes = BMP_WRITES.get();
        let actual = thumb::decode_first(&page, 317).unwrap();
        let cover = thumb::make(&book, 129).unwrap();
        assert_eq!(actual.full, expected.full);
        assert_eq!((actual.image.width, actual.image.height), (expected.image.width, expected.image.height));
        assert!(actual.image.pixels == expected.image.pixels);
        // The cover is drawn at the tile's size rather than scaled down from
        // the viewer's: the same size, and nearly the same pixels.
        assert_eq!((cover.width, cover.height), (tile.width, tile.height));
        let diff: u64 = cover.pixels.iter().zip(&tile.pixels).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
        assert!(diff / (cover.pixels.len() as u64) < 8, "mean difference {}", diff / cover.pixels.len() as u64);
        assert_eq!(BMP_WRITES.get() - writes, 0);
    }

    #[test]
    fn a_pdf_with_bytes_before_its_header_is_still_a_pdf() {
        // Readers look for "%PDF" in the first 1024 bytes; some writers put
        // a line or a mail header first.
        let d = dir();
        let clean = d.join("clean.pdf");
        pdf_of(&clean, 2);
        let mut data = b"Some junk before the header\n\n".to_vec();
        data.extend(std::fs::read(&clean).unwrap());
        let pdf = d.join("junk.pdf");
        std::fs::write(&pdf, &data).unwrap();
        assert_eq!(pages(&pdf).unwrap(), ["0001.bmp", "0002.bmp"]);
        assert!(image::load_from_memory(&read(&pdf.join("0001.bmp")).unwrap()).is_ok());
        // Starting at byte 1023, the last it may start at, it still is.
        let mut edge = vec![b' '; 1023];
        edge.extend(std::fs::read(&clean).unwrap());
        let edge_pdf = d.join("edge.pdf");
        std::fs::write(&edge_pdf, &edge).unwrap();
        assert_eq!(pages(&edge_pdf).unwrap().len(), 2);
        // Past 1024 bytes it is not taken for a PDF.
        let mut far = vec![b' '; 1100];
        far.extend(std::fs::read(&clean).unwrap());
        let far_pdf = d.join("far.pdf");
        std::fs::write(&far_pdf, &far).unwrap();
        assert!(pages(&far_pdf).is_err());
        // A ZIP whose first file is a PDF stays a ZIP.
        let zip = d.join("pdfs.cbz");
        zip_of(&zip, &[("a.pdf", &std::fs::read(&clean).unwrap()), ("b.jpg", b"b")]);
        assert_eq!(pages(&zip).unwrap(), ["a.pdf/0001.bmp", "a.pdf/0002.bmp", "b.jpg"]);
        // So does a TAR, though its first file starts at byte 512.
        let tar = d.join("pdfs.cbt");
        tar_of(&tar, &[("a.pdf", &std::fs::read(&clean).unwrap()), ("b.jpg", b"b")]);
        assert_eq!(pages(&tar).unwrap(), ["a.pdf/0001.bmp", "a.pdf/0002.bmp", "b.jpg"]);
        // "ustar" at byte 257 that is not a TAR's whole mark: still a PDF.
        let mut custard = vec![b' '; 256];
        custard.extend_from_slice(b"custard\n");
        custard.extend(std::fs::read(&clean).unwrap());
        let custard_pdf = d.join("custard.pdf");
        std::fs::write(&custard_pdf, &custard).unwrap();
        assert_eq!(pages(&custard_pdf).unwrap().len(), 2);
    }

    /// Names in a TAR are read as packers write them.
    ///
    /// That is with "./" first (`tar -cf book.cbt .`), "/" or a drive first
    /// (`tar -P`, Windows), "\\" between folders, a name that is not UTF-8, or
    /// a folder entry. Drives after those, or one after another, go too, as on
    /// Windows each would make the name absolute. A name that climbs out of the
    /// book with ".." is left out.
    #[test]
    fn tar_pages_read_by_their_cleaned_names() {
        let d = dir();
        let cbt = d.join("names.cbt");
        tar_raw(
            &cbt,
            &[
                (b"./", b""),
                (b"./p1.jpg", b"1"),
                (b"/scans/p2.jpg", b"2"),
                (b"C:\\scans\\p3.jpg", b"3"),
                (b"D:p6.jpg", b"6"),
                (b"../p4.jpg", b"4"),
                (b"\x91\xe6.jpg", b"5"),
                (b"./C:/D:/p7.jpg", b"7"),
                (b"/E:/drive/p8.jpg", b"8"),
                (b"C:D:p9.jpg", b"9"),
                (b"./C:../p10.jpg", b"10"),
            ],
        );
        let names = pages(&cbt).unwrap();
        assert_eq!(names.len(), 8, "{names:?}");
        for (name, data) in [
            ("p1.jpg", b"1"),
            ("scans/p2.jpg", b"2"),
            ("scans/p3.jpg", b"3"),
            ("\u{fffd}\u{fffd}.jpg", b"5"),
            ("p6.jpg", b"6"),
            ("p7.jpg", b"7"),
            ("drive/p8.jpg", b"8"),
            ("p9.jpg", b"9"),
        ] {
            assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
            assert_eq!(read(&cbt.join(name)).unwrap(), data, "{name}");
        }
    }

    /// Archives as other tools write them, with page names in Shift JIS from an
    /// old RAR, and "\" between folders and Deflate in a 7z.
    #[test]
    fn archives_from_other_packers_read_every_page() {
        let d = dir();
        let rar = d.join("old.cbr");
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar29);
        // 第01話_表紙.jpg and 第01話_本文.jpg in Shift JIS ("表" ends in the
        // byte of "\\").
        b.add_bytes(b"\x91\xe601\x98b_\x95\\\x8e\x86.jpg".to_vec(), b"cover".to_vec(), None, None).unwrap();
        b.add_bytes(b"\x91\xe601\x98b_\x96{\x95\xb6.jpg".to_vec(), b"text".to_vec(), None, None).unwrap();
        b.write_to_path(&rar, None).unwrap();
        let names = pages(&rar).unwrap();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"第01話_表紙.jpg".to_string()), "{names:?}");
        assert_eq!(read(&rar.join("第01話_本文.jpg")).unwrap(), b"text");
        assert_eq!(read(&rar.join("第01話_表紙.jpg")).unwrap(), b"cover");

        let sz = d.join("win.cb7");
        sevenz_of(&sz, &[("Chapter 1\\001.jpg", b"page")]);
        assert_eq!(pages(&sz).unwrap(), ["Chapter 1/001.jpg"]);
        assert_eq!(read(&sz.join("Chapter 1/001.jpg")).unwrap(), b"page");

        let deflate = d.join("deflate.cb7");
        let mut w = sevenz_rust2::ArchiveWriter::create(&deflate).unwrap();
        w.set_content_methods(vec![sevenz_rust2::EncoderMethod::DEFLATE.into()]);
        w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file("p1.jpg"), Some(&b"deflated"[..])).unwrap();
        w.finish().unwrap();
        assert_eq!(read(&deflate.join("p1.jpg")).unwrap(), b"deflated");

        // A name longer than the 100 bytes of a TAR header comes in an
        // entry of its own before the file.
        let long = format!("{}/p1.jpg", "chapter-".repeat(15));
        let cbt = d.join("long.cbt");
        tar_of(&cbt, &[(long.as_str(), b"long")]);
        assert_eq!(pages(&cbt).unwrap(), [long.as_str()]);
        assert_eq!(read(&cbt.join(&long)).unwrap(), b"long");
        // bsdtar and Python's tarfile put it in a PAX record instead.
        let pax_name = format!("第01話/{}.jpg", "とても長いファイル名".repeat(4));
        let pax = d.join("pax.cbt");
        tar_raw(&pax, &[(pax_name.as_bytes(), b"pax")]);
        assert_eq!(pages(&pax).unwrap(), [pax_name.as_str()]);
        assert_eq!(read(&pax.join(&pax_name)).unwrap(), b"pax");
    }

    /// A long strip on one PDF page keeps enough width to read zoomed in.
    #[test]
    fn a_long_pdf_strip_is_drawn_wide_enough() {
        let d = dir();
        let pdf = d.join("strip.pdf");
        pdf_sized(&pdf, 1, (100, 1500));
        let page = image::load_from_memory(&read(&pdf.join("0001.bmp")).unwrap()).unwrap();
        assert!(page.width() >= 800, "{} px wide", page.width());
    }

    /// Volumes kept in one archive add their pages in name order, each under
    /// its volume's name, among the archive's own pictures.
    #[test]
    fn a_book_inside_a_book_adds_its_pages() {
        let d = dir();
        let vol = |name: &str, pages: &[(&str, &[u8])]| {
            let p = d.join(name);
            zip_of(&p, pages);
            std::fs::read(&p).unwrap()
        };
        let v1 = vol("v1.cbz", &[("p2.jpg", b"1b"), ("p1.jpg", b"1a")]);
        let v10 = vol("v10.cbz", &[("p1.jpg", b"10a")]);
        let empty = vol("notes.zip", &[("a.txt", b"z")]);
        let outer = d.join("set.cbr");
        rar_of(
            &outer,
            &[("v10.cbz", &v10), ("cover.jpg", b"c"), ("v1.cbz", &v1), ("notes.zip", &empty), ("readme.txt", b"r")],
        );
        assert_eq!(pages(&outer).unwrap(), ["cover.jpg", "v1.cbz/p1.jpg", "v1.cbz/p2.jpg", "v10.cbz/p1.jpg"]);
        assert_eq!(read(&outer.join("v1.cbz/p2.jpg")).unwrap(), b"1b");
        assert_eq!(read(&outer.join("v10.cbz/p1.jpg")).unwrap(), b"10a");
        assert_eq!(read(&outer.join("cover.jpg")).unwrap(), b"c");
        assert!(read(&outer.join("v1.cbz/p3.jpg")).is_err());
    }

    /// Volumes stored as they are in an archive are opened where they lie. A
    /// packed one is read, for the cover only the first of them.
    ///
    /// The list of a set of volumes read each volume into memory, and the tile
    /// did so for the cover alone.
    #[test]
    fn books_inside_a_book_are_read_only_when_they_must_be() {
        let d = dir();
        let vol = |k: u8| {
            let p = d.join("v.cbz");
            zip_of(&p, &[("p1.jpg", &[k, 1]), ("p2.jpg", &[k, 2])]);
            std::fs::read(&p).unwrap()
        };
        let (v1, v2, v3) = (vol(1), vol(2), vol(3));
        let files: [(&str, &[u8]); 4] = [("v3.cbz", &v3), ("v1.cbz", &v1), ("note.txt", b"n"), ("v2.cbz", &v2)];
        let (zip, tar, rar) = (d.join("set.zip"), d.join("set.tar"), d.join("set.cbr"));
        zip_of(&zip, &files);
        tar_of(&tar, &files);
        rar_of(&rar, &files);
        // One with something before it, as a self-extracting ZIP has.
        let sfx = d.join("sfx.zip");
        std::fs::write(&sfx, [vec![7u8; 1000], std::fs::read(&zip).unwrap()].concat()).unwrap();
        for (path, reads) in [(&zip, 0), (&tar, 0), (&sfx, 0), (&rar, 1)] {
            hold(path, || {
                INNER_READS.set(0);
                assert_eq!(first_page(path).unwrap(), "v1.cbz/p1.jpg");
                assert_eq!(INNER_READS.get(), reads, "{}", path.display());
                let list = pages(path).unwrap();
                assert_eq!(list.len(), 6, "{}", path.display());
                assert_eq!(read(&path.join("v3.cbz/p2.jpg")).unwrap(), [3, 2]);
                assert_eq!(INNER_READS.get() > 0, reads > 0, "{}", path.display());
            });
        }
        // A volume without pictures is passed over for the cover too.
        let text = d.join("text.zip");
        zip_of(&text, &[("a.txt", b"t")]);
        let text = std::fs::read(&text).unwrap();
        zip_of(&zip, &[("v0.zip", &text), ("v1.cbz", &v1)]);
        assert_eq!(first_page(&zip).unwrap(), "v1.cbz/p1.jpg");
        zip_of(&zip, &[("v0.zip", &text)]);
        assert!(first_page(&zip).is_err() && pages(&zip).is_err());
    }

    /// Writes the books of the formats screen spec into tests/screens/formats,
    /// from the pictures in tests/screens/library. Run it with `cargo test
    /// --features devtools -- --ignored write_format_books`.
    #[test]
    #[ignore = "writes the screen spec's fixtures"]
    fn write_format_books() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens");
        let pic = |k: usize| std::fs::read(root.join(format!("library/pic_{k:02}.jpg"))).unwrap();
        let out = root.join("formats");
        std::fs::create_dir_all(&out).unwrap();
        let (p0, p1, p2) = (pic(0), pic(1), pic(2));
        rar_of(&out.join("comic.cbr"), &[("p1.jpg", &p0), ("p2.jpg", &p1), ("p3.jpg", &p2)]);
        let (p3, p4, p5) = (pic(3), pic(4), pic(5));
        sevenz_of(&out.join("comic.cb7"), &[("p1.jpg", &p3), ("p2.jpg", &p4), ("p3.jpg", &p5)]);
        let d = dir();
        let vol = |name: &str, a: usize, b: usize| {
            let p = d.join(name);
            zip_of(&p, &[("p1.jpg", &pic(a)), ("p2.jpg", &pic(b))]);
            std::fs::read(&p).unwrap()
        };
        let (v1, v2) = (vol("v1.cbz", 6, 7), vol("v2.cbz", 8, 9));
        rar_of(&out.join("volumes.cbr"), &[("v1.cbz", &v1), ("v2.cbz", &v2)]);
        pdf_of(&out.join("slides.pdf"), 3);
        // Tall pages with a wide one (pic 1) at page 4: 0 | 1-2 | 3 | 4-5 | 6.
        let pages: Vec<(String, Vec<u8>)> =
            [0, 3, 6, 1, 9, 0, 3].iter().enumerate().map(|(k, &p)| (format!("p{k}.jpg"), pic(p))).collect();
        let files: Vec<(&str, &[u8])> = pages.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        zip_of(&out.join("wide.cbz"), &files);
        // White pages of lines, numbered in full-width digits: the cover, a
        // page full of them, one with fewer, and last a dark one.
        let lines = |count: u32, ink: [u8; 3]| {
            let img = image::RgbImage::from_fn(600, 900, |x, y| {
                let row = y.wrapping_sub(90) / 48;
                let on = y >= 90 && row < count && (y - 90) % 48 < 20 && (60..540).contains(&x);
                image::Rgb(if on { ink } else { [252, 252, 252] })
            });
            let mut out = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
            out
        };
        let dark = [40, 40, 40];
        let (cover, full, fewer, last) =
            (lines(15, [190, 60, 40]), lines(15, dark), lines(10, dark), lines(15, [40, 70, 190]));
        zip_of(
            &out.join("uneven.cbz"),
            &[("第１０頁.png", &last), ("第３頁.png", &fewer), ("第２頁.png", &full), ("第１頁.png", &cover)],
        );
        // A comic that says what it is and that it is read left to right.
        let says = "<ComicInfo><Series>Rosier &amp; Friends</Series><Number>3</Number><Title>The Long Way Home</Title>\
            <Writer>Ann Writer</Writer><Penciller>Pen Drawer</Penciller><Summary>Four friends set out before dawn to \
            find the way back over the hills, and lose the map on the first day. What follows takes them past the \
            lake, the old mill and everyone they meant to avoid.</Summary><Manga>No</Manga></ComicInfo>";
        let own = root.join("comicinfo");
        std::fs::create_dir_all(&own).unwrap();
        let (a, b, c) = (pic(0), pic(3), pic(6));
        zip_of(
            &own.join("comic.cbz"),
            &[("p1.jpg", &a), ("p2.jpg", &b), ("p3.jpg", &c), ("ComicInfo.xml", says.as_bytes())],
        );
    }

    /// The sizes of AVIF and JPEG XL pages come from their first bytes, so a
    /// wide one stands alone in a spread.
    #[test]
    fn avif_and_jpeg_xl_pages_say_their_sizes() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let size = |name: &str| upright_size(&std::fs::read(fixtures.join(name)).unwrap());
        let png = size("still.png");
        assert!(png.is_some() && size("still.avif") == png && size("still.jxl") == png);
        assert_eq!(size("heif/sofa_grid1x5_420.avif"), Some((1024, 770)), "made of tiles");
        assert_eq!(upright_size(b"\xff\x0a"), None);
        assert_eq!(upright_size(b"\0\0\0\x18ftypavif"), None);
        let d = dir();
        let path = d.join("b.cbz");
        let wide = std::fs::read(fixtures.join("heif/sofa_grid1x5_420.avif")).unwrap();
        zip_of(&path, &[("1.png", &png_of((20, 30))), ("2.avif", &wide), ("3.png", &png_of((20, 30)))]);
        assert_eq!(wide_pages(&path, &pages(&path).unwrap(), usize::MAX).0, [false, true, false]);
    }

    #[test]
    fn a_book_says_what_its_comic_info_does() {
        let d = dir();
        let titled = |t: &str| format!("<ComicInfo><Title>{t}</Title></ComicInfo>").into_bytes();
        let (own, inner) = (titled("the book"), titled("a part"));
        let files: [(&str, &[u8]); 4] =
            [("a/ComicInfo.xml", &inner), ("__MACOSX/._ComicInfo.xml", b"x"), ("comicinfo.xml", &own), ("p.jpg", b"p")];
        for (name, write) in [("b.cbz", zip_of as fn(&Path, &[(&str, &[u8])])), ("b.cbr", rar_of), ("b.cb7", sevenz_of)]
        {
            let path = d.join(name);
            write(&path, &files);
            assert_eq!(comic_info(&path, Some("p.jpg")).unwrap().title.as_deref(), Some("the book"), "{name}");
        }
        let without = d.join("without.cbz");
        zip_of(&without, &[("p.jpg", b"p")]);
        assert_eq!(comic_info(&without, None), None);
        assert_eq!(comic_info(&d.join("gone.cbz"), None), None);
    }

    /// A large solid 7z shows its first page before all of it is unpacked.
    /// What it says at its end is read once asked for, and never from one
    /// that would be unpacked from the start for it.
    #[test]
    fn a_large_solid_7z_opens_without_its_comic_info() {
        let d = dir();
        let made = |name: &str, n: usize, size: usize| {
            let path = d.join(name);
            let mut files: Vec<(String, Vec<u8>)> =
                (0..n).map(|k| (format!("{k:02}.jpg"), vec![k as u8; size])).collect();
            files.push(("ComicInfo.xml".into(), b"<ComicInfo><Title>t</Title></ComicInfo>".to_vec()));
            let mut w = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
            let entries = files.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
            let readers = files.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
            w.push_archive_entries(entries, readers).unwrap();
            w.finish().unwrap();
            path
        };
        // SOLID_SOON is 1 MB in tests, SOLID_MAX 8 MB.
        let large = made("large.cb7", 20, 100 << 10);
        assert_eq!(comic_info(&large, Some("00.jpg")), None, "not waited for as it opens");
        assert!(comic_info(&large, None).is_some(), "read for the panel");
        assert_eq!(comic_info(&made("huge.cb7", 20, 500 << 10), None), None);
    }

    fn dir() -> TempDir {
        TempDir::new("book")
    }

    #[test]
    fn a_poisoned_archive_is_reopened_before_the_next_read() {
        let d = dir();
        let path = d.join("poisoned.cbz");
        zip_of(&path, &[("page.jpg", b"page")]);
        let archive = open(&path, None).unwrap();
        let result = crate::decoder::guard::<()>(&path, || {
            let _decoder = archive.lock().unwrap();
            panic!("archive decode failed");
        });
        assert!(result.is_err());
        assert!(archive.is_poisoned());
        assert_eq!(pages(&path).unwrap(), ["page.jpg"]);
        assert_eq!(read_page(&path, "page.jpg", PageSize::Viewer).unwrap().into_bytes(), b"page");
        assert!(!open(&path, None).unwrap().is_poisoned());
    }

    #[test]
    fn archive_pages_come_in_natural_order_without_other_files() {
        let d = dir();
        let p = d.join("vol1.cbz");
        zip_of(
            &p,
            &[
                ("p10.jpg", b"x"),
                ("p2.jpg", b"y"),
                ("notes.txt", b"z"),
                ("__MACOSX/._p2.jpg", b"w"),
                ("sub/p1.PNG", b"v"),
            ],
        );
        assert_eq!(pages(&p).unwrap(), ["p2.jpg", "p10.jpg", "sub/p1.PNG"]);
        assert_eq!(read_page(&p, "p2.jpg", PageSize::Viewer).unwrap().into_bytes(), b"y");
        assert_eq!(read(&p.join("sub/p1.PNG")).unwrap(), b"v", "a page read through its virtual path");
        assert!(read(&p.join("missing.jpg")).is_err());
        // The archive changed on disk: its new directory is read.
        zip_of(&p, &[("only.jpg", b"new one")]);
        assert_eq!(pages(&p).unwrap(), ["only.jpg"]);
        assert_eq!(read_page(&p, "only.jpg", PageSize::Viewer).unwrap().into_bytes(), b"new one");
        let empty = d.join("text.zip");
        zip_of(&empty, &[("a.txt", b"z")]);
        assert!(pages(&empty).is_err());
    }

    /// An EPUB inside an archive is read in its spine's order too.
    #[test]
    fn an_epub_inside_an_archive_follows_its_spine() {
        let d = dir();
        let epub = d.join("v1.epub");
        let opf = br#"<package><manifest><item id="a" href="a.jpg" media-type="image/jpeg"/><item id="b" href="b.jpg" media-type="image/jpeg"/></manifest><spine><itemref idref="b"/><itemref idref="a"/></spine></package>"#;
        let container = br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#;
        zip_of(&epub, &[("META-INF/container.xml", container), ("c.opf", opf), ("a.jpg", b"A"), ("b.jpg", b"B")]);
        let p = d.join("set.cbz");
        zip_of(&p, &[("0.jpg", b"0"), ("v1.epub", &std::fs::read(&epub).unwrap())]);
        let names = pages(&p).unwrap();
        assert_eq!(names, ["0.jpg", "v1.epub/b.jpg", "v1.epub/a.jpg"]);
        let read: Vec<Vec<u8>> =
            names.iter().map(|n| read_page(&p, n, PageSize::Viewer).unwrap().into_bytes()).collect();
        assert_eq!(read, [b"0", b"B", b"A"]);
    }

    #[test]
    fn epub_pages_follow_the_spine() {
        let d = dir();
        let p = d.join("manga.epub");
        let opf = r#"<package><manifest>
            <item id="p1" href="xhtml/p1.xhtml" media-type="application/xhtml+xml"/>
            <item id="p2" href="xhtml/p2.xhtml" media-type="application/xhtml+xml"/>
            <item id="cover" href="img/cover.jpg" media-type="image/jpeg"/>
            </manifest><spine><itemref idref="cover"/><itemref idref="p2"/><itemref idref="p1"/></spine></package>"#;
        zip_of(
            &p,
            &[
                ("mimetype", b"application/epub+zip"),
                (
                    "META-INF/container.xml",
                    br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                ),
                ("OEBPS/content.opf", opf.as_bytes()),
                ("OEBPS/xhtml/p1.xhtml", br#"<html><body><img src="../img/a.jpg"/></body></html>"#),
                (
                    "OEBPS/xhtml/p2.xhtml",
                    br#"<html><body><svg><image width="1" xlink:href="../img/b.jpg"/></svg></body></html>"#,
                ),
                ("OEBPS/img/cover.jpg", b"c"),
                ("OEBPS/img/a.jpg", b"a"),
                ("OEBPS/img/b.jpg", b"b"),
            ],
        );
        assert_eq!(pages(&p).unwrap(), ["OEBPS/img/cover.jpg", "OEBPS/img/b.jpg", "OEBPS/img/a.jpg"]);
        // A chapter can have its pages in one document. With a fixed layout a document is a
        // page, with pictures laid over it.
        // The first repeats the cover, whose other pages stay.
        let chapter = br#"<html><body><img src="a.jpg"/><hr/><img src="b.jpg"/><img src="a.jpg"/><img src="c.jpg"/></body></html>"#;
        for (meta, want) in [
            ("", vec!["a.jpg", "b.jpg", "c.jpg", "d.jpg"]),
            (r#"<meta property="rendition:layout">pre-paginated</meta>"#, vec!["a.jpg", "d.jpg"]),
            (r#"<meta name="fixed-layout" content="true"/>"#, vec!["a.jpg", "d.jpg"]),
        ] {
            let opf = format!(
                r#"<package><metadata>{meta}</metadata><manifest><item id="v" href="v.xhtml"/><item id="t" href="t.xhtml"/><item id="u" href="u.xhtml"/></manifest>
                <spine><itemref idref="v"/><itemref idref="t"/><itemref idref="u"/></spine></package>"#
            );
            let p = d.join(format!("chapters{}.epub", meta.len()));
            zip_of(
                &p,
                &[
                    (CONTAINER, br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#),
                    ("c.opf", opf.as_bytes()),
                    ("v.xhtml", br#"<html><body><img src="a.jpg"/></body></html>"#),
                    ("t.xhtml", chapter),
                    ("u.xhtml", br#"<html><body><img src="d.jpg"/></body></html>"#),
                    ("a.jpg", b"a"),
                    ("b.jpg", b"b"),
                    ("c.jpg", b"c"),
                    ("d.jpg", b"d"),
                ],
            );
            assert_eq!(pages(&p).unwrap(), want, "{meta}");
        }
        // A text EPUB has no picture pages.
        let text = d.join("novel.epub");
        zip_of(
            &text,
            &[
                (
                    "META-INF/container.xml",
                    br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#,
                ),
                ("c.opf", br#"<package><manifest><item id="t" href="t.xhtml"/></manifest><spine><itemref idref="t"/></spine></package>"#),
                ("t.xhtml", b"<html><body><p>Once upon a time</p></body></html>"),
            ],
        );
        assert!(pages(&text).is_err());
    }

    /// A blank page a book uses again and again is there each time, or the pages after
    /// it would change sides. A cover and a title page with one picture show it once.
    #[test]
    fn a_picture_an_epub_uses_again_has_its_page() {
        let d = dir();
        let p = d.join("again.epub");
        let docs = ["cover", "cover", "blank", "one", "blank", "blank", "two"];
        let items: String =
            docs.iter().enumerate().map(|(k, _)| format!(r#"<item id="d{k}" href="d{k}.xhtml"/>"#)).collect();
        let refs: String = (0..docs.len()).map(|k| format!(r#"<itemref idref="d{k}"/>"#)).collect();
        let nav = r#"<html><body><nav epub:type="toc"><ol><li><a href="d1.xhtml">Title</a></li><li><a href="d6.xhtml">Two</a></li></ol></nav></body></html>"#;
        let opf = format!(
            r#"<package><manifest>{items}<item id="nav" href="nav.xhtml" properties="nav"/></manifest><spine>{refs}</spine></package>"#
        );
        let texts: Vec<(String, String)> = docs
            .iter()
            .enumerate()
            .map(|(k, name)| (format!("d{k}.xhtml"), format!(r#"<html><body><img src="{name}.jpg"/></body></html>"#)))
            .collect();
        let mut files: Vec<(&str, &[u8])> = vec![
            (
                "META-INF/container.xml",
                br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#,
            ),
            ("c.opf", opf.as_bytes()),
            ("nav.xhtml", nav.as_bytes()),
        ];
        files.extend(texts.iter().map(|(n, t)| (n.as_str(), t.as_bytes())));
        files.extend(["cover.jpg", "blank.jpg", "one.jpg", "two.jpg"].map(|n| (n, n.as_bytes())));
        zip_of(&p, &files);
        assert_eq!(pages(&p).unwrap(), ["cover.jpg", "blank.jpg", "one.jpg", "blank.jpg", "blank.jpg", "two.jpg"]);
        let at: Vec<usize> = contents(&p).iter().map(|c| c.page).collect();
        assert_eq!(at, [0, 5]);
    }

    #[test]
    fn a_spread_keeps_the_cover_alone() {
        let s = Layout { spread: true, rtl: true, vertical: false, cover: true };
        assert_eq!(s.view(0, 6), [0]);
        assert_eq!(s.view(1, 6), [1, 2]);
        assert_eq!(s.view(5, 6), [5], "a last odd page stays alone");
        assert_eq!(s.view_start(2), 1);
        assert_eq!(s.view_start(4), 3);
        assert_eq!(s.step(0, 1, 6), Some(1));
        assert_eq!(s.step(1, 1, 6), Some(3));
        assert_eq!(s.step(3, 1, 6), Some(5));
        assert_eq!(s.step(5, 1, 6), None, "past the end");
        assert_eq!(s.step(3, -1, 6), Some(1));
        assert_eq!(s.step(1, -1, 6), Some(0));
        assert_eq!(s.step(0, -1, 6), None);
        let one = Layout { spread: false, rtl: false, vertical: false, cover: true };
        assert_eq!(one.view(3, 6), [3]);
        assert_eq!(one.step(3, 2, 6), Some(5));
        assert_eq!(Layout::from_bits(s.to_bits()), s);
        assert_eq!(Layout::from_bits(one.to_bits()), one);
        // Vertical scroll goes one page at a time, even from a spread.
        let v = Layout { vertical: true, ..s };
        assert_eq!(v.view(1, 6), [1]);
        assert_eq!(v.step(1, 1, 6), Some(2));
        assert_eq!(Layout::from_bits(v.to_bits()), v);
    }

    #[test]
    fn a_wide_page_beside_a_tall_one_is_joined_within_the_pixel_budget() {
        // A 3600x200 banner beside a 4000x8000 portrait, at the portrait's
        // height, would be 148000 pixels wide, over a billion pixels.
        let (w, h) = joined_size(&[(3600, 200), (4000, 8000)]);
        assert!(u64::from(w) * u64::from(h) <= MAX_JOINED_PIXELS, "{w}x{h}");
        assert!(h > 0 && w > 0);
        // Rounded widths still fit (a 1-pixel page is kept 1 pixel wide).
        let (w, h) = joined_size(&[(685, 1), (1, 2160)]);
        assert!(u64::from(w) * u64::from(h) <= MAX_JOINED_PIXELS, "{w}x{h}");
        // Pages that fit are joined at the tallest one's height.
        assert_eq!(joined_size(&[(2, 4), (1, 2)]), (4, 4));
    }

    #[test]
    fn joined_pages_share_a_height_and_read_right_to_left() {
        let page = |w, h, v| crate::pixels::Bgra { width: w, height: h, pixels: vec![v; (w * h * 4) as usize] };
        let j = join_pages(vec![page(2, 4, 10), page(1, 2, 200)], true);
        assert_eq!((j.width, j.height), (4, 4), "the small page is scaled to height 4");
        // Right to left: the second page is on the left.
        assert_eq!(j.pixels[0], 200);
        assert_eq!(j.pixels[(2 * 4) as usize], 10);
        let l = join_pages(vec![page(2, 4, 10), page(2, 4, 200)], false);
        assert_eq!(l.pixels[0], 10);
    }

    #[test]
    fn epub_attributes_and_paths() {
        assert_eq!(attr(r#" id="a" href="b c.jpg""#, "href").as_deref(), Some("b c.jpg"));
        assert_eq!(attr(r#" xlink:href='x.jpg'"#, "href"), None, "href inside xlink:href is not href");
        assert_eq!(join("OEBPS/xhtml", "../img/a.jpg#frag"), "OEBPS/img/a.jpg");
        // References are URLs, so a name in another script comes percent-encoded.
        assert_eq!(join("img", "caf%C3%A9.jpg"), "img/café.jpg");
        assert_eq!(join("img", "%E7%AC%AC1%E8%A9%B1.jpg"), "img/第1話.jpg");
        assert_eq!(join("", "100%.jpg"), "100%.jpg", "a lone % stays");
        // The package's own path in container.xml is a URL too.
        assert_eq!(package_path("My%20Book/package.opf"), "My Book/package.opf");
        assert_eq!(tags("<item a/><itemref b/>", "item").count(), 1);
    }

    /// A ZIP packed on an older Japanese, Chinese or Korean Windows keeps its
    /// names in the code page of that time.
    ///
    /// Every page is there under its own name, also one with a character whose
    /// second byte is that of `\` (十, 表, ソ). Such pages went missing.
    #[test]
    fn a_zip_with_names_in_an_old_code_page_has_all_its_pages() {
        let dir = TempDir::new("zip-names");
        let path = dir.join("book.cbz");
        let japanese = ["漫画\\表紙.jpg", "漫画\\第十話.jpg", "漫画\\十.jpg", "漫画\\ソ.jpg", "漫画\\予告編.jpg"];
        let chinese = ["漫画/封面.jpg", "漫画/第一话.jpg", "漫画/第二话 我们的城市.jpg"];
        for (names, encoding) in [(&japanese[..], encoding_rs::SHIFT_JIS), (&chinese[..], encoding_rs::GBK)] {
            let raw: Vec<Vec<u8>> = names.iter().map(|n| encoding.encode(n).0.into_owned()).collect();
            let data: Vec<Vec<u8>> = (0..names.len()).map(|k| vec![k as u8 + 1; 40]).collect();
            let files: Vec<(&[u8], &[u8])> = raw.iter().zip(&data).map(|(n, d)| (&n[..], &d[..])).collect();
            zip_of_raw(&path, &files);
            let mut book = Archive::open(&path).unwrap();
            let want: Vec<String> = names.iter().map(|n| n.replace('\\', "/")).collect();
            assert_eq!(book.names(), want);
            for (name, data) in want.iter().zip(&data) {
                assert_eq!(&book.read(name, 100).unwrap(), data, "{name}");
            }
            assert_eq!(pages(&path).unwrap().len(), names.len());
        }
        // One that is no such text reads as it did, as the DOS code page.
        zip_of_raw(&path, &[(b"caf\x82.jpg", b"1")]);
        assert_eq!(Archive::open(&path).unwrap().names(), ["café.jpg"]);
    }
}
