//! RAR sets, which are one archive split into volumes (book.part1.rar,
//! book.part2.rar, ..., or book.rar, book.r00, ... in older sets), read as one
//! book from the first.
//!
//! A volume's headers say whether it is part of a set and which one it is, but
//! not what the next one is called. As unrar does, rosier finds the next name
//! from the first's.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A file's size and modification time as rosier last saw it, None when
/// it was not there. A set is read again when any of its files changes.
pub(crate) type Stamp = (PathBuf, Option<(u64, Option<SystemTime>)>);

fn stamp_of(path: &Path, md: Option<&std::fs::Metadata>) -> Stamp {
    (path.to_path_buf(), md.map(|m| (m.len(), m.modified().ok())))
}

/// Whether the file of `s` is still as it was.
pub(crate) fn unchanged(s: &Stamp) -> bool {
    stamp_of(&s.0, std::fs::metadata(&s.0).ok().as_ref()) == *s
}

/// A set read from its first volume.
pub(crate) struct Set {
    /// The files of the set, in the order of its volumes. None when no
    /// later volume was there to read.
    pub(crate) members: Option<Vec<rars::ArchiveMember>>,
    /// The later volumes' files.
    pub(crate) paths: Vec<PathBuf>,
    /// The later volumes as they were when read, and the names the next
    /// one may take when it was not there (still being copied, say).
    pub(crate) stamps: Vec<Stamp>,
}

/// Reads the set that the first of `volumes`, read from `path`, begins, and
/// puts its later volumes after it in `volumes`. None when it does not begin
/// one.
///
/// The later volumes go as far as they go together, so one that does not fit
/// the ones before is left out, with those after it. With none to read (not
/// there yet), `volumes` is as it was.
pub(crate) fn open_set(volumes: &mut Vec<rars::Archive>, path: &Path) -> Option<Set> {
    let first = volumes.first()?;
    if !first.is_volume() || first.is_first_volume() == Some(false) || first.has_next_volume() == Some(false) {
        return None;
    }
    let (later, mut paths, stamps) = later_volumes(first, path);
    if later.is_empty() {
        return Some(Set { members: None, paths, stamps });
    }
    volumes.extend(later);
    loop {
        match rars::volume_members(volumes) {
            Ok(members) => return Some(Set { members: Some(members), paths, stamps }),
            Err(e) if volumes.len() > 2 => {
                log::warn!(
                    "{}: {e}; read without {}",
                    path.display(),
                    paths.last().map_or(String::new(), |p| p.display().to_string())
                );
                volumes.pop();
                paths.pop();
            }
            Err(e) => {
                log::warn!("{}: its volumes do not go together: {e}", path.display());
                volumes.truncate(1);
                paths.clear();
                return Some(Set { members: None, paths, stamps });
            }
        }
    }
}

/// The volumes after `first`, read from `path`, when it is the first volume of
/// a set, with their files and the stamps `Set` keeps.
///
/// Each must say it is a volume, not the first, and (when its headers number
/// it) the one that comes next. They are taken up to the last, or up to one
/// that is not there or does not fit.
fn later_volumes(first: &rars::Archive, path: &Path) -> (Vec<rars::Archive>, Vec<PathBuf>, Vec<Stamp>) {
    let (mut volumes, mut paths, mut stamps) = (Vec::new(), Vec::new(), Vec::new());
    // Which naming the set turned out to use, once one volume is found.
    let mut naming = None;
    let mut promised = first.has_next_volume();
    for k in 1.. {
        let names = next_names(first, path, k);
        let tried = || names.iter().enumerate().filter(|(i, _)| naming.is_none_or(|n| n == *i));
        let found = tried().find_map(|(i, p)| {
            let p = p.as_ref()?;
            let (v, md) = volume(p, k)?;
            goes_on(volumes.last().unwrap_or(first), &v).then(|| (i, p.clone(), v, md))
        });
        let Some((i, p, v, md)) = found else {
            // The last one said another follows, or did not say.
            if promised != Some(false) {
                if promised == Some(true) {
                    log::warn!("{}: volume {} of the set is not there or does not fit", path.display(), k + 1);
                }
                // Stamped as they are, so one there but not readable yet
                // (still being copied) is read again once it changes.
                stamps.extend(
                    tried().filter_map(|(_, p)| p.as_ref()).map(|p| stamp_of(p, std::fs::metadata(p).ok().as_ref())),
                );
            }
            break;
        };
        naming = Some(i);
        promised = v.has_next_volume();
        stamps.push(stamp_of(&p, Some(&md)));
        volumes.push(v);
        paths.push(p);
        if promised == Some(false) {
            break;
        }
    }
    (volumes, paths, stamps)
}

/// Whether `next` begins with the rest of the file that `before` ends in the middle of, or
/// with a whole one where it ends with one. A volume of another set can have the
/// number that is due, and the reader takes it for the one that follows.
fn goes_on(before: &rars::Archive, next: &rars::Archive) -> bool {
    let cut = before.member_refs().last().filter(|m| m.is_split_after());
    let rest = next.member_refs().next().filter(|m| m.is_split_before());
    cut.map(|m| m.name_bytes().to_vec()) == rest.map(|m| m.name_bytes().to_vec())
}

/// Where volume `k` (counting the first as 0) may be.
///
/// It is tried by part from the first's own name (as unrar counts on from it,
/// keeping its case and its .cbr), then named as the first's headers say, then
/// in the old way (.r00).
fn next_names(first: &rars::Archive, path: &Path, k: usize) -> [Option<PathBuf>; 3] {
    [part_name(path).map(|n| n.nth(path, k)), first.volume_path(path, k), rars::volume_name::old_style(path, k)]
}

/// Volume `k` of a set at `path`, when it is one, with its file's
/// metadata from when it was read.
fn volume(path: &Path, k: usize) -> Option<(rars::Archive, std::fs::Metadata)> {
    let f = std::fs::File::open(path).ok()?;
    let md = f.metadata().ok()?;
    let v = rars::ArchiveReader::read_reader(std::io::BufReader::new(f)).ok()?;
    let fits = v.is_volume() && v.is_first_volume() != Some(true) && v.volume_index().is_none_or(|i| i == k as u64);
    fits.then_some((v, md))
}

/// A file name `<head><number><tail>` of a volume named by part, such as
/// book.part01 and .rar.
struct PartName<'a> {
    head: &'a str,
    number: usize,
    width: usize,
    tail: &'a str,
}

impl PartName<'_> {
    /// Volume `k` of the set, counting from this one, beside `path`.
    fn nth(&self, path: &Path, k: usize) -> PathBuf {
        let width = self.width;
        path.with_file_name(format!("{}{:0width$}{}", self.head, self.number + k, self.tail))
    }
}

/// The parts of a name ending in .partN.rar or .partN.cbr, any case.
fn part_name(path: &Path) -> Option<PartName<'_>> {
    let name = path.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    if !(ext.eq_ignore_ascii_case("rar") || ext.eq_ignore_ascii_case("cbr")) {
        return None;
    }
    let head = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &stem[head.len()..];
    let tag = head.len().checked_sub(5).filter(|&at| head.is_char_boundary(at))?;
    if digits.is_empty() || !head[tag..].eq_ignore_ascii_case(".part") {
        return None;
    }
    Some(PartName { head, number: digits.parse().ok()?, width: digits.len(), tail: &name[stem.len()..] })
}

/// The sets among `files` (paths of one walk), by their first volume, with
/// their later volumes' files as they were read.
///
/// Those are left out of the library, as the first shows them, and count in the
/// first's size and time, so a volume copied in later shows as a change to the
/// book. Only a .part1.rar (or .cbr) with a second part beside it is opened, so
/// a walk of other books reads no more. A part that does not fit a set beside
/// it stays a book of its own.
pub(crate) fn sets_in(files: &[PathBuf]) -> std::collections::HashMap<PathBuf, Vec<Stamp>> {
    use rayon::prelude::*;
    let parts: std::collections::HashSet<&Path> =
        files.iter().filter(|p| part_name(p).is_some_and(|n| n.number > 1)).map(PathBuf::as_path).collect();
    if parts.is_empty() {
        return Default::default();
    }
    let firsts: Vec<&PathBuf> = files
        .iter()
        .filter(|p| part_name(p).is_some_and(|n| n.number == 1 && parts.contains(n.nth(p, 1).as_path())))
        .collect();
    firsts.par_iter().filter_map(|p| Some(((*p).clone(), later_stamps(p)?))).collect()
}

/// Whether the file at `path` is named as the first of a set by part.
pub fn is_first(path: &Path) -> bool {
    part_name(path).is_some_and(|n| n.number == 1)
}

/// The later volumes of the set that the file at `path` begins, as `sets_in` has them.
pub(crate) fn set_at(path: &Path) -> Option<Vec<Stamp>> {
    let second = part_name(path).filter(|n| n.number == 1)?.nth(path, 1);
    // By the name it has, as in a walk. Where names ignore case, STORY.PART2.RAR would be
    // there for story.part2.rar as well.
    let mut beside = std::fs::read_dir(path.parent()?).ok()?.flatten();
    beside.find(|e| Some(e.file_name().as_os_str()) == second.file_name())?;
    sets_in(&[path.to_path_buf(), second]).remove(path)
}

/// The files of the later volumes of the set that `first` begins, none when it begins none.
pub fn later_files(first: &Path) -> Vec<PathBuf> {
    let rar = first.extension().is_some_and(|e| e.eq_ignore_ascii_case("rar") || e.eq_ignore_ascii_case("cbr"));
    let archive = || rars::ArchiveReader::read_reader(std::io::BufReader::new(std::fs::File::open(first).ok()?)).ok();
    let set = rar.then(archive).flatten().and_then(|a| open_set(&mut vec![a], first));
    set.map_or_default(|s| s.paths)
}

/// The stamps of the later volumes of the set at `first` that were there,
/// read again only when one of its files changed since the last walk.
fn later_stamps(first: &Path) -> Option<Vec<Stamp>> {
    type Seen = std::collections::HashMap<PathBuf, (Stamp, Vec<Stamp>, Vec<Stamp>)>;
    static SEEN: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let now = stamp_of(first, std::fs::metadata(first).ok().as_ref());
    let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|s| s.get(first).cloned());
    if let Some((was, found, all)) = seen
        && was == now
        && all.iter().all(unchanged)
    {
        return (!found.is_empty()).then_some(found);
    }
    let set = std::fs::File::open(first)
        .ok()
        .and_then(|f| rars::ArchiveReader::read_reader(std::io::BufReader::new(f)).ok())
        .and_then(|a| open_set(&mut vec![a], first));
    let (found, all) = match set {
        Some(set) if !set.paths.is_empty() => {
            let found: Vec<Stamp> = set.stamps.iter().filter(|s| set.paths.contains(&s.0)).cloned().collect();
            (found, set.stamps)
        }
        // A first volume with no later one read is looked at again when
        // the names it waits for change.
        Some(mut set) => {
            set.stamps.extend(
                part_name(first).map(|n| n.nth(first, 1)).map(|p| stamp_of(&p, std::fs::metadata(&p).ok().as_ref())),
            );
            (Vec::new(), set.stamps)
        }
        // The second part beside it is not one of its volumes. It is
        // looked at again when it changes.
        None => (
            Vec::new(),
            part_name(first)
                .map(|n| n.nth(first, 1))
                .iter()
                .map(|p| stamp_of(p, std::fs::metadata(p).ok().as_ref()))
                .collect(),
        ),
    };
    SEEN.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_default()
        .insert(first.to_path_buf(), (now, found.clone(), all));
    (!found.is_empty()).then_some(found)
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    /// The bytes of a RAR holding `pages` pictures of 40,000 bytes each,
    /// split into volumes of 60,000 bytes when `split`.
    pub fn rar(format: rars::ArchiveVersion, pages: usize, split: bool) -> Vec<Vec<u8>> {
        let mut b = rars::Builder::new(format).store(true);
        if split {
            b = b.volume_size(Some(60_000));
        }
        for k in 0..pages {
            b.add_bytes(format!("{k:02}.jpg").into_bytes(), vec![k as u8; 40_000], None, None).unwrap();
        }
        if split { b.build_volumes(None).unwrap() } else { vec![b.to_bytes().unwrap()] }
    }

    pub fn write(dir: &Path, names: &[&str], volumes: Vec<Vec<u8>>) {
        assert_eq!(names.len(), volumes.len());
        for (n, v) in names.iter().zip(volumes) {
            std::fs::write(dir.join(n), v).unwrap();
        }
    }

    /// The walk leaves out the later volumes of a set and nothing else. A lone
    /// archive named as a second part, and two books of their own named part1
    /// and part2, stay books.
    #[test]
    fn a_walk_leaves_out_only_the_later_volumes_of_a_set() {
        let d = TempDir::new("rarset-walk");
        write(&d.0, &["set.part1.rar", "set.part2.rar", "set.part3.rar"], rar(rars::ArchiveVersion::Rar50, 4, true));
        write(&d.0, &["Big.PART01.RAR", "Big.PART02.RAR", "Big.PART03.RAR"], rar(rars::ArchiveVersion::Rar50, 4, true));
        write(&d.0, &["Old.PART1.CBR", "Old.PART2.CBR", "Old.PART3.CBR"], rar(rars::ArchiveVersion::Rar40, 4, true));
        write(&d.0, &["lone.part2.rar"], rar(rars::ArchiveVersion::Rar50, 1, false));
        write(&d.0, &["two.part1.rar"], rar(rars::ArchiveVersion::Rar50, 1, false));
        write(&d.0, &["two.part2.rar"], rar(rars::ArchiveVersion::Rar50, 1, false));
        let mut shown: Vec<String> = crate::media::scan(&d.0, &[])
            .entries
            .iter()
            .map(|e| e.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        shown.sort();
        assert_eq!(
            shown,
            ["Big.PART01.RAR", "Old.PART1.CBR", "lone.part2.rar", "set.part1.rar", "two.part1.rar", "two.part2.rar"]
        );
    }

    /// The library's size and time of a set are its volumes', so a volume
    /// copied in later is a change to the book.
    #[test]
    fn a_set_in_the_library_changes_when_a_volume_comes() {
        let d = TempDir::new("rarset-entry");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        let volumes = rar(rars::ArchiveVersion::Rar50, 4, true);
        let total: u64 = volumes.iter().map(|v| v.len() as u64).sum();
        let last = volumes[2].clone();
        write(&d.0, &names, volumes);
        std::fs::remove_file(d.0.join(names[2])).unwrap();
        let size = |d: &Path| crate::media::scan(d, &[]).entries.iter().map(|e| e.size).collect::<Vec<_>>();
        let before = size(&d.0);
        assert_eq!(before.len(), 1);
        std::fs::write(d.0.join(names[2]), last).unwrap();
        assert_eq!(size(&d.0), [total]);
        assert!(before[0] < total);
    }

    /// A later volume from another set stops the set there, and the pages
    /// of the volumes before it still read.
    #[test]
    fn a_volume_that_does_not_fit_leaves_the_ones_before() {
        let d = TempDir::new("rarset-misfit");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        let mut volumes = rar(rars::ArchiveVersion::Rar50, 6, true);
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50).store(true).volume_size(Some(60_000));
        for k in 0..6 {
            b.add_bytes(format!("other{k:02}.jpg").into_bytes(), vec![9; 40_000], None, None).unwrap();
        }
        volumes[2] = b.build_volumes(None).unwrap().swap_remove(2);
        write(&d.0, &names, volumes[..3].to_vec());
        let first = d.0.join(names[0]);
        let pages = crate::book::pages(&first).unwrap();
        assert!(pages.len() >= 2, "{pages:?}");
        for p in &pages {
            assert!(crate::archive::Archive::open(&first).unwrap().read(p, u64::MAX).is_ok(), "{p} reads");
        }
    }

    /// A book opened while only its first volume is there reads the rest
    /// once the others are copied in.
    #[test]
    fn a_first_volume_opened_alone_reads_the_others_when_they_come() {
        let d = TempDir::new("rarset-alone");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        let volumes = rar(rars::ArchiveVersion::Rar50, 4, true);
        let first = d.0.join(names[0]);
        std::fs::write(&first, &volumes[0]).unwrap();
        let some = crate::book::pages(&first).unwrap();
        assert!(some.len() < 4, "{some:?}");
        for p in &some {
            assert!(a_read(&first, p), "{p}");
        }
        write(&d.0, &names[1..], volumes[1..].to_vec());
        assert_eq!(crate::book::pages(&first).unwrap().len(), 4);
    }

    /// A later volume opened alone lists no page that began in the volume
    /// before it.
    #[test]
    fn a_later_volume_alone_lists_only_whole_pages() {
        let d = TempDir::new("rarset-orphan");
        let volumes = rar(rars::ArchiveVersion::Rar50, 4, true);
        let second = d.0.join("story.part2.rar");
        std::fs::write(&second, &volumes[1]).unwrap();
        let a = crate::archive::Archive::open(&second).unwrap();
        for p in a.names() {
            assert!(a_read(&second, &p), "{p}");
        }
    }

    /// A volume still being copied when the folder is walked is left out
    /// of the library once it is whole.
    #[test]
    fn a_volume_copied_in_after_a_walk_joins_its_set() {
        let d = TempDir::new("rarset-copying");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        let volumes = rar(rars::ArchiveVersion::Rar50, 4, true);
        let last = volumes[2].clone();
        write(&d.0, &names, volumes);
        std::fs::write(d.0.join(names[2]), &last[..5]).unwrap();
        let shown = |d: &Path| crate::media::scan(d, &[]).entries.len();
        assert_eq!(shown(&d.0), 2, "the set and the part not yet readable");
        std::fs::write(d.0.join(names[2]), last).unwrap();
        assert_eq!(shown(&d.0), 1);
    }

    /// A page read from a set gives no more than `max` bytes, even when
    /// its header says it holds fewer than its data does (a broken set).
    #[test]
    fn a_set_page_reads_no_more_than_the_most_asked_for() {
        let d = TempDir::new("rarset-max");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        write(&d.0, &names, rar(rars::ArchiveVersion::Rar50, 4, true));
        let mut a = crate::archive::Archive::open(&d.0.join(names[0])).unwrap();
        let page = a.names()[0].clone();
        a.forge_sizes(0);
        assert!(a.read(&page, 1000).is_err(), "40,000 bytes are more than 1,000");
    }

    /// A book inside a set is read again when one of the set's volumes
    /// changes, as the set is.
    #[test]
    fn a_book_inside_a_set_keeps_the_sets_volumes() {
        let d = TempDir::new("rarset-inner");
        let mut zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut zip));
            w.start_file("01.jpg", zip::write::SimpleFileOptions::default()).unwrap();
            std::io::Write::write_all(&mut w, &[1; 100]).unwrap();
            w.finish().unwrap();
        }
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50).store(true).volume_size(Some(60_000));
        b.add_bytes(b"inner.cbz".to_vec(), zip, None, None).unwrap();
        b.add_bytes(b"02.jpg".to_vec(), vec![2; 80_000], None, None).unwrap();
        let volumes = b.build_volumes(None).unwrap();
        let names: Vec<String> = (0..volumes.len()).map(|k| format!("story.part{}.rar", k + 1)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        write(&d.0, &names, volumes);
        let first = d.0.join(names[0]);
        assert_eq!(crate::book::others_of(&first, Some("inner.cbz")).len(), names.len() - 1);
    }

    /// A later volume replaced by one of the same length, with a time older
    /// than the first volume's, is still a change to the book.
    #[test]
    fn a_volume_replaced_with_the_same_length_is_a_change() {
        let d = TempDir::new("rarset-same");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        write(&d.0, &names, rar(rars::ArchiveVersion::Rar50, 4, true));
        let stamp = |d: &Path| {
            crate::media::scan(d, &[]).entries.iter().map(|e| (e.size, e.mtime, e.mtime_ns)).collect::<Vec<_>>()
        };
        let before = stamp(&d.0);
        // The same volume of a set with the same names and sizes, other bytes.
        let mut b = rars::Builder::new(rars::ArchiveVersion::Rar50).store(true).volume_size(Some(60_000));
        for k in 0..4 {
            b.add_bytes(format!("{k:02}.jpg").into_bytes(), vec![k as u8 + 100; 40_000], None, None).unwrap();
        }
        let other = b.build_volumes(None).unwrap().swap_remove(1);
        let second = d.0.join(names[1]);
        assert_eq!(other.len() as u64, std::fs::metadata(&second).unwrap().len(), "the same length");
        let old = std::fs::metadata(&second).unwrap().modified().unwrap() - std::time::Duration::from_secs(3600);
        std::fs::write(&second, other).unwrap();
        std::fs::File::options().write(true).open(&second).unwrap().set_modified(old).unwrap();
        let after = stamp(&d.0);
        assert_eq!(after.len(), 1, "still one book");
        assert_ne!(after, before);
    }

    fn a_read(book: &Path, page: &str) -> bool {
        crate::archive::Archive::open(book).unwrap().read(page, u64::MAX).is_ok()
    }

    /// A set whose last volume is not there yet opens with the pages it
    /// has, and opens afresh with all of them once that volume is copied in.
    #[test]
    fn a_set_opens_again_when_its_missing_volume_comes() {
        let d = TempDir::new("rarset-missing");
        let names = ["story.part1.rar", "story.part2.rar", "story.part3.rar"];
        let volumes = rar(rars::ArchiveVersion::Rar50, 4, true);
        let last = volumes[2].clone();
        write(&d.0, &names, volumes);
        let first = d.0.join(names[0]);
        std::fs::remove_file(d.0.join(names[2])).unwrap();
        let a = crate::archive::Archive::open(&first).unwrap();
        let others: Vec<(&Path, bool)> = a.other_files().iter().map(|s| (s.0.as_path(), s.1.is_some())).collect();
        assert_eq!(
            others,
            [(d.0.join(names[1]).as_path(), true), (d.0.join(names[2]).as_path(), false)],
            "the second volume, and the third it waits for"
        );
        let some = crate::book::pages(&first).unwrap();
        assert!(!some.is_empty() && some.len() < 4, "{some:?}");
        for p in &some {
            assert!(a_read(&first, p), "{p}: a page that goes on into the missing volume is not listed");
        }
        std::fs::write(d.0.join(names[2]), last).unwrap();
        assert_eq!(crate::book::pages(&first).unwrap().len(), 4);
    }

    #[test]
    fn a_part_name_counts_on_in_its_own_case_and_width() {
        let p = Path::new("/b/Story.PART01.CBR");
        let n = part_name(p).unwrap();
        assert_eq!((n.number, n.width), (1, 2));
        assert_eq!(n.nth(p, 1), Path::new("/b/Story.PART02.CBR"));
        assert_eq!(n.nth(p, 99), Path::new("/b/Story.PART100.CBR"));
        assert_eq!(
            part_name(Path::new("story.part9.rar")).unwrap().nth(Path::new("story.part9.rar"), 1),
            Path::new("story.part10.rar")
        );
        for name in ["story.rar", "story.part.rar", "partners.rar", "story.part1.zip", "book1.rar", "ü.part1.rar"] {
            assert_eq!(
                part_name(Path::new(name)).map(|n| n.number),
                if name == "ü.part1.rar" { Some(1) } else { None },
                "{name}"
            );
        }
    }
}
