//! Brings the index in line with what is on the disk, folder by folder. It sees
//! new, edited, renamed and deleted files, and drives that were taken out.

use super::*;

/// What a source sync changed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncStats {
    /// Items whose file changed (size or time).
    ///
    /// Their date taken is read again, since the file may now say another. A
    /// video's length, place and watch profile are forgotten, since it may be
    /// another video.
    pub changed_ids: Vec<i64>,
    pub added: usize,
    pub changed: usize,
    pub missing: usize,
    /// How many folders and files could not be read. Their items were left as
    /// they were.
    pub unreadable: usize,
    /// Files deleted while their folder was there and made again under the
    /// same name. Their turns and bookmarks are forgotten with them.
    pub replaced: Vec<PathBuf>,
    /// The paths where a deleted file was that another one was moved to.
    pub moved_onto: Vec<PathBuf>,
    /// The ids of the files `replaced` dropped. SQLite may give the new
    /// file the same id, so what is kept in memory by id is dropped too.
    pub replaced_ids: Vec<i64>,
    /// Files renamed or moved within their source, from and to. What the user
    /// set for them goes with them.
    pub renamed: Vec<(PathBuf, PathBuf)>,
    /// The folders renamed or moved with all that was in them.
    pub renamed_folders: Vec<(PathBuf, PathBuf)>,
    /// How many items indexed before rosier kept the nanoseconds of mtime now
    /// have them. Nothing changed for the user, but the index is read again so
    /// the next change within a second is seen.
    pub backfilled: usize,
    /// Files deleted, edited or renamed, as they were. Their thumbnails are
    /// of no more use. Not those of a drive taken out, which come back.
    pub gone: Vec<Entry>,
    /// A folder whose scan was overtaken each time it was made, so that what it found is in the
    /// index only as far as the others put it there. It is to be scanned again.
    pub overtaken: bool,
}

impl SyncStats {
    /// Adds what another source's sync changed. Every field is named, so one
    /// added later is not left out here.
    pub fn add(&mut self, other: SyncStats) {
        let SyncStats {
            changed_ids,
            added,
            changed,
            missing,
            unreadable,
            replaced,
            moved_onto,
            replaced_ids,
            renamed,
            renamed_folders,
            backfilled,
            gone,
            overtaken,
        } = other;
        self.changed_ids.extend(changed_ids);
        self.added += added;
        self.changed += changed;
        self.missing += missing;
        self.unreadable += unreadable;
        self.replaced.extend(replaced);
        self.moved_onto.extend(moved_onto);
        self.replaced_ids.extend(replaced_ids);
        self.renamed.extend(renamed);
        self.renamed_folders.extend(renamed_folders);
        self.backfilled += backfilled;
        self.gone.extend(gone);
        self.overtaken |= overtaken;
    }

    pub fn is_empty(&self) -> bool {
        // Unreadable paths alone change nothing in the index.
        self.added == 0 && self.changed == 0 && self.missing == 0 && self.backfilled == 0 && self.renamed.is_empty()
    }
}

fn kind_code(kind: Kind) -> i64 {
    match kind {
        Kind::Image => 0,
        Kind::Video => 1,
        Kind::Book => 2,
    }
}

/// Puts one file into the index ahead of its source's scan, so a file opened
/// from the command line shows before the rest of its folder is read.
///
/// The scan then finds it known and leaves it alone. Does nothing for a file no
/// source holds or rosier does not show.
///
/// Returns whether it is another file than the deleted one of its name, whose marks
/// went with it.
pub fn add_file(conn: &Connection, path: &Path) -> Result<bool> {
    // Another rosier may put the file in meanwhile and give it stars.
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    let all = sources(&tx)?;
    let Some(src) = super::source_of(&all, path).map(|si| &all[si]) else { return Ok(false) };
    let ignore_case = cfg!(any(windows, target_os = "macos"));
    let replaced = noting_change(&tx, src.id, || add_file_with(&tx, src, path, ignore_case))?;
    tx.commit()?;
    Ok(replaced)
}

/// [`add_file`] on a folder whose names ignore case (`ignore_case`) or not.
fn add_file_with(conn: &Connection, src: &Source, path: &Path, ignore_case: bool) -> Result<bool> {
    let Some(e) = media::entry_in_folder(path) else { return Ok(false) };
    if ignore_case && let Some((id, old)) = known_in_another_case(conn, src.id, &e.path)? {
        // Its marks follow it, as in a scan.
        all_or_nothing(conn, || {
            rename_file(conn, src, id, &old, &e.path)?;
            folders_in_case(&old, &e.path).try_for_each(|(was, now)| rename_folder(conn, was, now))
        })?;
        return Ok(false);
    }
    if moved_here(conn, src, &e)? {
        return Ok(false);
    }
    // One the last scan did not find, back since. As in a scan, another file of the
    // name has none of its marks.
    let away = conn
        .query_row("SELECT id, size, mtime, mtime_ns, missing FROM item WHERE path = ?1", [path_blob(&e.path)], |r| {
            let was = media::Version {
                size: r.get::<_, i64>(1)? as u64,
                mtime: r.get::<_, i64>(2)? as u64,
                mtime_ns: r.get(3)?,
            };
            Ok((r.get::<_, i64>(0)?, was, r.get::<_, i64>(4)?))
        })
        .optional()?;
    let mut replaced = false;
    if let Some((id, was, missing)) = away.filter(|(_, _, missing)| *missing != 0) {
        if missing == GONE && !was.same_as(e.version()) {
            replaced = true;
            super::forget_replaced(conn, id, &e.path)?;
        } else {
            // Edited while its drive was out: as in a scan, what was read of it is not
            // the file's any more.
            if !was.same_as(e.version()) {
                super::forget_content(conn, id)?;
            }
            conn.execute(
                "UPDATE item SET missing = 0, size = ?2, mtime = ?3, mtime_ns = ?4 WHERE id = ?1",
                params![id, e.size as i64, e.mtime as i64, e.mtime_ns],
            )?;
        }
    }
    conn.execute(
        &insert_item("INSERT OR IGNORE"),
        params![src.id, path_blob(&e.path), kind_code(e.kind), e.size as i64, e.mtime as i64, e.mtime_ns],
    )?;
    Ok(replaced)
}

/// A path as it is compared where names ignore case.
pub(super) fn fold(path: &[u8]) -> String {
    String::from_utf8_lossy(path).to_lowercase()
}

/// The file of the index that `path` was before it was renamed in case only.
fn known_in_another_case(conn: &Connection, source: i64, path: &Path) -> Result<Option<(i64, PathBuf)>> {
    let blob = path_blob(path);
    let known = conn.query_row("SELECT 1 FROM item WHERE path = ?1", [blob], |_| Ok(())).optional()?;
    if known.is_some() {
        return Ok(None);
    }
    let folded = fold(blob);
    let mut st = conn.prepare("SELECT id, path FROM item WHERE source_id = ?1")?;
    let mut rows = st.query([source])?;
    while let Some(row) = rows.next()? {
        let old = row.get_ref(1)?.as_blob()?;
        if fold(old) == folded {
            let old = blob_path(old.to_vec());
            // A volume may tell case apart after all, and have both.
            let both = std::fs::canonicalize(&old).is_ok_and(|now| now == old);
            return Ok((!both).then_some((row.get(0)?, old)));
        }
    }
    Ok(None)
}

/// Notes a rename, which nothing else about the files tells another rosier.
pub(super) fn count_rename(conn: &Connection) -> Result<()> {
    let count = "INSERT INTO case_renames (one, n) VALUES (1, 1) ON CONFLICT(one) DO UPDATE SET n = n + 1";
    conn.prepare_cached(count)?.execute([])?;
    Ok(())
}

/// Has file `id`, and what is kept by path of it, follow it from `old` to `new`.
fn rename_file(conn: &Connection, src: &Source, id: i64, old: &Path, new: &Path) -> Result<()> {
    conn.prepare_cached("UPDATE item SET path = ?2 WHERE id = ?1")?.execute(params![id, path_blob(new)])?;
    count_rename(conn)?;
    // What an earlier file of the new name left (a folder removed keeps turns
    // and bookmarks by path) gives way to the file's own.
    for table in super::tables::by_path() {
        conn.prepare_cached(&format!("DELETE FROM {table} WHERE path = ?1"))?.execute([path_blob(new)])?;
        conn.prepare_cached(&format!("UPDATE {table} SET path = ?2 WHERE path = ?1"))?
            .execute(params![path_blob(old), path_blob(new)])?;
    }
    // A board is no place for a name given in private mode.
    if !is_private(conn, src.id) {
        conn.prepare_cached("UPDATE board_item SET path = ?2 WHERE path = ?1")?
            .execute(params![path_blob(old), path_blob(new)])?;
    }
    conn.prepare_cached("UPDATE OR REPLACE recent SET path = ?2 WHERE path = ?1")?
        .execute(params![path_blob(old), path_blob(new)])?;
    Ok(())
}

/// Has what is kept of the folder `was`, and of those in it, follow it to `now`.
fn rename_folder(conn: &Connection, was: &Path, now: &Path) -> Result<()> {
    for table in ["book_layout", "folder_color", "excluded", "kept_folder", "recent"] {
        // A book not followed yet takes its own along (see `rename_file`).
        let of_folders = if table == "book_layout" {
            "AND NOT EXISTS (SELECT 1 FROM item WHERE item.path = book_layout.path)"
        } else {
            ""
        };
        conn.prepare_cached(&format!(
            "UPDATE OR REPLACE {table} SET path = CAST(?2 || substr(path, length(?1) + 1) AS BLOB)
             WHERE substr(path, 1, length(?1)) = ?1 {of_folders}
               AND (length(path) = length(?1) OR substr(path, length(?1) + 1, 1) IN ({SEPARATORS}))"
        ))?
        .execute(params![path_blob(was), path_blob(now)])?;
    }
    Ok(())
}

/// The folders a file renamed from `from` to `to` in case only is in, by their
/// names before and now, those with a new name.
pub fn folders_in_case<'a>(from: &'a Path, to: &'a Path) -> impl Iterator<Item = (&'a Path, &'a Path)> {
    from.ancestors().zip(to.ancestors()).skip(1).take_while(|(a, b)| a != b)
}

/// The folders that went as a whole with the files `moves` moved, from and to. Such a
/// folder is not there any more, its files that are found again are in one place, no other
/// folder went there, and none of the files `known` before was there. A file of it may be
/// gone, as one is deleted as well.
pub fn folders_moved<'a>(
    moves: &'a [(PathBuf, PathBuf)],
    known: impl Iterator<Item = &'a Path>,
) -> Vec<(PathBuf, PathBuf)> {
    if moves.is_empty() {
        return Vec::new();
    }
    let mut had_files: HashSet<&Path> = HashSet::new();
    for file in known {
        file.ancestors().skip(1).take_while(|dir| had_files.insert(dir)).for_each(drop);
    }
    // Where each folder went, or None when its files went to several places.
    let mut went: HashMap<&Path, Option<&Path>> = HashMap::new();
    for (from, to) in moves {
        let mut together = true;
        for (was, now) in from.ancestors().zip(to.ancestors()).skip(1).take_while(|(was, now)| was != now) {
            let place = went.entry(was).or_insert(together.then_some(now));
            if !together || *place != Some(now) {
                *place = None;
            }
            // Under another name, the folders around them are not the same.
            together &= was.file_name() == now.file_name();
        }
    }
    let mut came: HashMap<&Path, usize> = HashMap::new();
    went.values().flatten().for_each(|now| *came.entry(now).or_default() += 1);
    let whole = |was: &Path, now: &Path| came[now] == 1 && !had_files.contains(now) && is_gone(was);
    let folders = went.into_iter().filter_map(|(was, now)| Some((was, now?)));
    let mut folders: Vec<(PathBuf, PathBuf)> =
        folders.filter(|(was, now)| whole(was, now)).map(|(was, now)| (was.into(), now.into())).collect();
    folders.sort();
    folders
}

/// Whether nothing is at `path`, which the disk has to say. A folder that cannot be read tells
/// nothing.
fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// What the files of a scan were named before.
#[derive(Default)]
struct Moves {
    /// The name each had in the index, by its name now.
    files: HashMap<PathBuf, Vec<u8>>,
    /// See `folders_moved`.
    folders: Vec<(PathBuf, PathBuf)>,
}

/// What tells a file by its size, its time and either its name or its folder.
type Key<'a> = (&'a std::ffi::OsStr, &'a Path, u64, u64, u32);

/// What tells the file at `path` wherever it is moved.
fn kept_name(path: &Path, v: media::Version) -> Option<Key<'_>> {
    Some((path.file_name()?, Path::new(""), v.size, v.mtime, 0))
}

/// What tells the file at `path` whatever its name is in that folder. A time in whole seconds
/// does not.
fn kept_folder(path: &Path, v: media::Version) -> Option<Key<'_>> {
    (v.mtime_ns != 0).then_some((path.extension()?, path.parent()?, v.size, v.mtime, v.mtime_ns))
}

/// Finds which of the files `scanned`, those not `known` by name, had another name before.
///
/// A file renamed or moved keeps its size and time. It is the one file `gone` that had them
/// and the same name, or was in the same folder with a time precise enough to tell. When
/// two of either could be meant it is nobody's, unless their folder went as a whole. `on_disk` is
/// where a file of the index still is.
fn moves(scanned: &[Entry], known: &Known, on_disk: &HashSet<&Path>, gone: impl Fn(&Path, i64, i64) -> bool) -> Moves {
    // Another file may have been there once, which was deleted since.
    let is_new = |e: &&Entry| {
        known.get(path_blob(&e.path)).is_none_or(|(_, was, missing)| *missing == GONE && !was.same_as(e.version()))
    };
    let new: Vec<&Entry> = scanned.iter().filter(|e| e.size > 0 && !known.is_empty()).filter(is_new).collect();
    if new.is_empty() {
        return Moves::default();
    }
    let sizes: HashSet<(u64, u64)> = new.iter().map(|e| (e.size, e.mtime)).collect();
    let alike = known.iter().filter(|(_, (_, was, _))| sizes.contains(&(was.size, was.mtime)));
    let old: Vec<(PathBuf, i64, media::Version, i64)> =
        alike.map(|(path, (id, was, missing))| (blob_path(path.clone()), *id, *was, *missing)).collect();
    // One deleted by an earlier scan is nobody else's while a file like it is still there.
    let there: HashSet<Key> =
        old.iter().filter(|o| on_disk.contains(o.0.as_path())).filter_map(|o| kept_name(&o.0, o.2)).collect();
    let mut folder_gone: HashMap<&Path, bool> = HashMap::new();
    let old: Vec<&(PathBuf, i64, media::Version, i64)> = old
        .iter()
        .filter(|(path, id, was, missing)| {
            gone(path, *id, *missing)
                && (*missing == 0 || kept_name(path, *was).is_none_or(|key| !there.contains(&key)))
        })
        // A scan leaves some files out that are there (the film of a Live Photo).
        .filter(|(path, ..)| {
            path.parent().is_some_and(|dir| *folder_gone.entry(dir).or_insert_with(|| is_gone(dir))) || is_gone(path)
        })
        .collect();
    if old.is_empty() {
        return Moves::default();
    }
    let same = |was: media::Version, e: &Entry| was.same_as(e.version()) || same_set(was, e);
    let mut moves = Moves::default();
    let mut taken: HashSet<&Path> = HashSet::new();
    for by_name in [true, false] {
        // The files gone and the new ones of each key. Of two or more of either, no one knows.
        let mut pairs: HashMap<Key, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (k, o) in old.iter().enumerate().filter(|(_, o)| !taken.contains(o.0.as_path())) {
            let key = if by_name { kept_name(&o.0, o.2) } else { kept_folder(&o.0, o.2) };
            if let Some(key) = key {
                pairs.entry(key).or_default().0.push(k);
            }
        }
        for (k, e) in new.iter().enumerate().filter(|(_, e)| !moves.files.contains_key(&e.path)) {
            let key = if by_name { kept_name(&e.path, e.version()) } else { kept_folder(&e.path, e.version()) };
            if let Some(found) = key.and_then(|key| pairs.get_mut(&key)) {
                found.1.push(k);
            }
        }
        for (from, to) in pairs.into_values() {
            if let ([from], [to]) = (from.as_slice(), to.as_slice())
                && same(old[*from].2, new[*to])
            {
                taken.insert(&old[*from].0);
                moves.files.insert(new[*to].path.clone(), path_blob(&old[*from].0).to_vec());
            }
        }
    }
    let names: Vec<PathBuf> = known.keys().map(|k| blob_path(k.clone())).collect();
    let pairs: Vec<(PathBuf, PathBuf)> =
        moves.files.iter().map(|(to, from)| (blob_path(from.clone()), to.clone())).collect();
    moves.folders = folders_moved(&pairs, names.iter().map(PathBuf::as_path));
    // The others of such a folder are where they were in it.
    let by_path: HashMap<&Path, media::Version> = old.iter().map(|o| (o.0.as_path(), o.2)).collect();
    for e in new {
        let from = |(was, now): &(PathBuf, PathBuf)| Some(was.join(e.path.strip_prefix(now).ok()?));
        if !moves.files.contains_key(&e.path)
            && let Some(from) = moves.folders.iter().find_map(from)
            && by_path.get(from.as_path()).is_some_and(|was| same(*was, e))
            && !taken.contains(from.as_path())
        {
            moves.files.insert(e.path.clone(), path_blob(&from).to_vec());
        }
    }
    moves
}

/// Has the file of the index that `e`, not known by its name, was before it was renamed or
/// moved follow it, with its folder if all of that went. Whether there was one.
fn moved_here(conn: &Connection, src: &Source, e: &Entry) -> Result<bool> {
    let known = known_files(conn, src)?;
    let mut drives = known_drives(conn, src)?;
    drives.retain(|d| own_device(d) != Some(true));
    // A file on a drive that is out is not gone.
    let gone = |old: &Path, _, missing| missing != OUT && !drives.iter().any(|d| old.starts_with(d));
    let paths: Vec<PathBuf> = known.keys().map(|k| blob_path(k.clone())).collect();
    let alike = |p: &&PathBuf| p.file_name() == e.path.file_name() && !is_gone(p);
    let on_disk: HashSet<&Path> = paths.iter().filter(alike).map(PathBuf::as_path).collect();
    let mut moves = moves(std::slice::from_ref(e), &known, &on_disk, gone);
    let Some(old) = moves.files.remove(&e.path) else { return Ok(false) };
    let (id, _, _) = known[&old];
    all_or_nothing(conn, || {
        // One deleted there before gives way to it, as in a scan.
        if let Some((gone, ..)) = known.get(path_blob(&e.path)) {
            super::forget_replaced(conn, *gone, &e.path)?;
        }
        rename_file(conn, src, id, &blob_path(old), &e.path)?;
        // The version of a comic in volumes has their names in it.
        conn.execute(
            "UPDATE item SET missing = 0, size = ?2, mtime = ?3, mtime_ns = ?4 WHERE id = ?1",
            params![id, e.size as i64, e.mtime as i64, e.mtime_ns],
        )?;
        moves.folders.iter().try_for_each(|(was, now)| rename_folder(conn, was, now))
    })?;
    Ok(true)
}

/// What the index knows of the files of `src`.
fn known_files(conn: &Connection, src: &Source) -> Result<Known> {
    let mut st = conn.prepare("SELECT path, id, size, mtime, mtime_ns, missing FROM item WHERE source_id = ?1")?;
    let rows = st.query_map([src.id], |r| {
        let was =
            media::Version { size: r.get::<_, i64>(2)? as u64, mtime: r.get::<_, i64>(3)? as u64, mtime_ns: r.get(4)? };
        Ok((r.get(0)?, (r.get(1)?, was, r.get(5)?)))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The file at `path` as the index had it.
fn as_it_was(id: i64, path: PathBuf, was: media::Version) -> Entry {
    let kind = media::kind_of(&path).unwrap_or(Kind::Image);
    Entry { id, path, kind, size: was.size, mtime: was.mtime, mtime_ns: was.mtime_ns }
}

/// Whether the book `e`, renamed, is what it was then. The names of a RAR set's
/// volumes are in its nanoseconds (see `media::entry_in_folder`), and change with its folder's.
pub fn same_set(was: media::Version, e: &Entry) -> bool {
    rosier_media::rarset::is_first(&e.path) && (was.size, was.mtime) == (e.size, e.mtime)
}

/// `item.missing` of a file deleted while its source folder was there.
const GONE: i64 = 1;
/// `item.missing` of a file whose source folder, or the drive below it that
/// has the file, was not there (a drive taken out).
const OUT: i64 = 2;

/// Rescans one source and reconciles the index with what is on disk.
pub fn sync_source(conn: &mut Connection, src: &Source) -> Result<SyncStats> {
    sync_source_with(conn, src, cfg!(any(windows, target_os = "macos")))
}

#[cfg(test)]
std::thread_local! {
    /// Run once by the next sync right after its scan of the disk. Tests use it
    /// for another rosier syncing in between.
    static AFTER_SCAN: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

/// Whether `dir` is on another device than its parent folder, as a mount point
/// with its drive in is. None where that cannot be told (not Unix).
fn own_device(dir: &Path) -> Option<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let parent = dir.parent()?;
        Some(std::fs::metadata(dir).ok()?.dev() != std::fs::metadata(parent).ok()?.dev())
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// How often a scan that another rosier overtook is made again.
const TRIES: usize = 5;

/// [`sync_source`] on a folder whose names ignore case (`ignore_case`) or not.
pub(crate) fn sync_source_with(conn: &mut Connection, src: &Source, ignore_case: bool) -> Result<SyncStats> {
    // Overtaken that often, it says so, and is made again a little later.
    for _ in 0..TRIES {
        let before = changes_of(conn, src)?;
        let scan = crate::dirs::scan(&src.path);
        if let Some(stats) = sync_scan_since(conn, src, ignore_case, before, scan, &own_device)? {
            return Ok(stats);
        }
    }
    Ok(SyncStats { overtaken: true, ..SyncStats::default() })
}

/// How often what the index has of `src` changed, or None when that left the library.
fn changes_of(conn: &Connection, src: &Source) -> Result<Option<i64>> {
    let changes = "SELECT changes FROM source WHERE id = ?1 AND path = ?2";
    Ok(conn.query_row(changes, params![src.id, path_blob(&src.path)], |r| r.get(0)).optional()?)
}

/// Does `f`, and notes when it changes what the index has of source `id`. A scan of the disk begun
/// before that may be older than the change.
fn noting_change<T>(conn: &Connection, id: i64, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let before = conn.total_changes();
    let done = f()?;
    if conn.total_changes() != before {
        conn.prepare_cached("UPDATE source SET changes = changes + 1 WHERE id = ?1")?.execute([id])?;
    }
    Ok(done)
}

/// The drives seen below `src` by now.
fn known_drives(conn: &Connection, src: &Source) -> Result<Vec<PathBuf>> {
    let mut st = conn.prepare("SELECT path FROM drive WHERE source_id = ?1")?;
    let rows = st.query_map([src.id], |r| r.get(0))?;
    Ok(rows.map(|r| r.map(blob_path)).collect::<Result<_, _>>()?)
}

/// Which of the drives seen below `src` are out now, with their folder gone or
/// on the device around it. Notes the drives `scan` found, for when they go.
///
/// The folder may hold files of its own that the drive hid. It is a plain
/// folder only once none of the files the library knew there are `away`.
fn drives_out(
    tx: &rusqlite::Transaction,
    src: &Source,
    scan: &media::Scan,
    own_device: &dyn Fn(&Path) -> Option<bool>,
    away: &[PathBuf],
) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let known = known_drives(tx, src)?;
    for d in &known {
        if scan.drives.contains(d) || own_device(d) == Some(true) {
            continue;
        }
        let below = |p: &Path| p.starts_with(d);
        if scan.entries.iter().any(|e| below(&e.path)) && !away.iter().any(|p| below(p)) {
            tx.execute("DELETE FROM drive WHERE source_id = ?1 AND path = ?2", params![src.id, path_blob(d)])?;
        } else {
            out.push(d.clone());
        }
    }
    for d in scan.drives.iter().filter(|d| !known.contains(d)) {
        tx.execute("INSERT INTO drive (source_id, path) VALUES (?1, ?2)", params![src.id, path_blob(d)])?;
    }
    Ok(out)
}

/// What a scan saw of a folder, not written to the index yet. The tests of the models take the
/// two steps of [`sync_source`] apart with it.
#[cfg(test)]
pub(crate) struct Look(Option<i64>, media::Scan);

/// Looks at the disk for a scan of `src`.
#[cfg(test)]
pub(crate) fn look(conn: &Connection, src: &Source) -> Result<Look> {
    Ok(Look(changes_of(conn, src)?, crate::dirs::scan(&src.path)))
}

/// Writes what `look` saw, or nothing when another rosier wrote since (None). A scan then looks
/// again.
#[cfg(test)]
pub(crate) fn write_look(conn: &mut Connection, src: &Source, Look(before, scan): Look) -> Result<Option<SyncStats>> {
    sync_scan_since(conn, src, cfg!(any(windows, target_os = "macos")), before, scan, &own_device)
}

#[cfg(test)]
fn sync_scan(
    conn: &mut Connection,
    src: &Source,
    ignore_case: bool,
    scan: media::Scan,
    own_device: &dyn Fn(&Path) -> Option<bool>,
) -> Result<SyncStats> {
    let before = changes_of(conn, src)?;
    Ok(sync_scan_since(conn, src, ignore_case, before, scan, own_device)?.expect("nothing overtook it"))
}

/// Puts a file in (`verb`) with a number no file had before it, not one that went
/// either (see `last_gone`).
fn insert_item(verb: &str) -> String {
    format!(
        "{verb} INTO item (id, source_id, path, kind, size, mtime, mtime_ns, missing)
         VALUES (1 + MAX(IFNULL((SELECT MAX(id) FROM item), 0), IFNULL((SELECT id FROM last_gone), 0)),
                 ?1, ?2, ?3, ?4, ?5, ?6, 0)"
    )
}

/// What the index knows of a source's files: the id, the version and how it is
/// missing, by path.
type Known = HashMap<Vec<u8>, (i64, media::Version, i64)>;

/// Writes the files `scan` found, new, edited or back, and takes them out of
/// `known`. Those in `moved` had another name there.
fn note_found(
    tx: &Connection,
    src: &Source,
    ignore_case: bool,
    scan: &media::Scan,
    known: &mut Known,
    moved: &Moves,
    stats: &mut SyncStats,
) -> Result<()> {
    let scanned = &scan.entries;
    // Where names ignore case, a file renamed in case only ("Photo.jpg" to
    // "PHOTO.jpg") is the same file, found by its name folded.
    let mut folded: HashMap<String, Vec<u8>> =
        if ignore_case { known.keys().map(|k| (fold(k), k.clone())).collect() } else { HashMap::new() };
    // A name still on disk as it was is that file's own, even where a
    // volume tells case apart after all (case-sensitive APFS).
    let on_disk: HashSet<&[u8]> =
        if ignore_case { scanned.iter().map(|e| path_blob(&e.path)).collect() } else { HashSet::new() };
    let mut insert = tx.prepare(&insert_item("INSERT"))?;
    let mut update =
        tx.prepare("UPDATE item SET kind = ?2, size = ?3, mtime = ?4, mtime_ns = ?5, missing = 0 WHERE id = ?1")?;
    let mut in_case = std::collections::BTreeSet::new();
    for e in scanned {
        let kind = kind_code(e.kind);
        let (size, mtime, ns) = (e.size as i64, e.mtime as i64, e.mtime_ns);
        let mut found = known.remove(path_blob(&e.path));
        let mut renamed = false;
        if found.is_none()
            && ignore_case
            && let key = fold(path_blob(&e.path))
            && folded
                .get(&key)
                .is_some_and(|old| !on_disk.contains(old.as_slice()) && !scan.unseen(&blob_path(old.clone())))
            && let Some(old) = folded.remove(&key)
            && let Some(was) = known.remove(&old)
        {
            let from = blob_path(old.clone());
            rename_file(tx, src, was.0, &from, &e.path)?;
            for (was, now) in folders_in_case(&from, &e.path) {
                in_case.insert((was.to_path_buf(), now.to_path_buf()));
            }
            stats.gone.push(as_it_was(was.0, blob_path(old.clone()), was.1));
            stats.renamed.push((blob_path(old), e.path.clone()));
            found = Some(was);
            renamed = true;
        }
        if found.as_ref().is_none_or(|(.., missing)| *missing == GONE)
            && let Some(old) = moved.files.get(&e.path)
            && let Some(was) = known.remove(old)
        {
            if let Some((id, ..)) = found {
                super::forget_replaced(tx, id, &e.path)?;
                stats.moved_onto.push(e.path.clone());
                stats.replaced_ids.push(id);
            }
            let from = blob_path(old.clone());
            rename_file(tx, src, was.0, &from, &e.path)?;
            stats.gone.push(as_it_was(was.0, from.clone(), was.1));
            stats.renamed.push((from, e.path.clone()));
            found = Some(was);
            renamed = true;
        }
        // Deleted while its folder was there, and another file under
        // its name now (an image generator counting from 1 again): a new
        // file, without the old one's favourite, stars or place.
        if let Some((id, was, GONE)) = &found
            && !was.same_as(e.version())
            && !(renamed && same_set(*was, e))
        {
            super::forget_replaced(tx, *id, &e.path)?;
            stats.replaced.push(e.path.clone());
            stats.replaced_ids.push(*id);
            found = None;
        }
        match found {
            None => {
                insert.execute(params![src.id, path_blob(&e.path), kind, size, mtime, ns])?;
                stats.added += 1;
            }
            Some((id, was, missing)) => {
                let missing = missing != 0;
                let edited = !(was.same_as(e.version()) || renamed && same_set(was, e));
                if edited || missing {
                    update.execute(params![id, kind, size, mtime, ns])?;
                    stats.changed += 1;
                } else if was.mtime_ns != e.mtime_ns {
                    // Indexed before the nanoseconds were kept, or renamed.
                    update.execute(params![id, kind, size, mtime, ns])?;
                    stats.backfilled += 1;
                }
                // Edited (not only back from a drive taken out): the date
                // taken it had may not be the file's any more, nor a
                // video's length or where the user stopped in it.
                if edited {
                    super::forget_content(tx, id)?;
                    stats.changed_ids.push(id);
                    stats.gone.push(as_it_was(id, e.path.clone(), was));
                }
            }
        }
    }
    // Once for each, after the files in them.
    for (was, now) in in_case.into_iter().chain(moved.folders.iter().cloned()) {
        rename_folder(tx, &was, &now)?;
        stats.renamed_folders.push((was, now));
    }
    Ok(())
}

/// Marks what is left in `known`, which this scan did not find, as deleted or,
/// where `is_out`, as away with its drive.
fn note_away(
    tx: &Connection,
    scan: &media::Scan,
    known: Known,
    is_out: impl Fn(&Path) -> bool,
    stats: &mut SyncStats,
) -> Result<()> {
    let mut gone = tx.prepare("UPDATE item SET missing = ?2 WHERE id = ?1")?;
    for (path, (id, was, missing)) in known {
        let path = blob_path(path);
        // Not read this time (no permission, an I/O error) is not gone.
        if scan.unseen(&path) {
            continue;
        }
        let how = if is_out(&path) { OUT } else { GONE };
        if missing == 0 {
            gone.execute([id, how])?;
            stats.missing += 1;
        } else if missing == OUT && how == GONE {
            // Its drive is back without it: deleted meanwhile.
            gone.execute([id, GONE])?;
        }
        if how == GONE && missing != GONE {
            stats.gone.push(as_it_was(id, path, was));
        }
    }
    Ok(())
}

/// Reconciles the index with what `scan` found in `src`. `own_device` tells
/// whether a folder is a mount point with its drive in, and `before` is what
/// `changes_of` gave before the scan. Returns None, with nothing written, when
/// the index changed since. The scan may be older than that.
fn sync_scan_since(
    conn: &mut Connection,
    src: &Source,
    ignore_case: bool,
    before: Option<i64>,
    scan: media::Scan,
    own_device: &dyn Fn(&Path) -> Option<bool>,
) -> Result<Option<SyncStats>> {
    let scanned = &scan.entries;
    #[cfg(test)]
    if let Some(hook) = AFTER_SCAN.with(|h| h.take()) {
        hook();
    }
    // The disk is asked before the lock below is taken. A drive that has gone to
    // sleep takes seconds to answer, and a star or a favorite given meanwhile
    // waits for the lock.
    let mount_now = own_device(&src.path);
    let is_dir = src.path.is_dir();
    let seen: HashMap<PathBuf, Option<bool>> = known_drives(conn, src)?
        .into_iter()
        .filter(|d| !scan.drives.contains(d))
        .map(|d| {
            let now = own_device(&d);
            (d, now)
        })
        .collect();
    // A drive another rosier noted since then is asked about after all.
    let own_device = |d: &Path| seen.get(d).copied().unwrap_or_else(|| own_device(d));
    // What the database knows is read with the write lock held: another
    // rosier on the same library (opened twice) can add the same new file
    // between a read and the writes, which then failed on the duplicate.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    // Taken out of the library meanwhile, by another rosier.
    let Some(now) = changes_of(&tx, src)? else { return Ok(Some(SyncStats::default())) };
    if before != Some(now) {
        return Ok(None);
    }
    let mut known = known_files(&tx, src)?;
    // The files known that this scan did not find, but for those deleted.
    let away: Vec<PathBuf> = {
        let found: HashSet<&[u8]> = scanned.iter().map(|e| path_blob(&e.path)).collect();
        let away = known.iter().filter(|(path, known)| known.2 != GONE && !found.contains(path.as_slice()));
        away.map(|(path, _)| blob_path(path.clone())).collect()
    };
    // Not there at all (a drive taken out): its files keep their marks
    // for when it is back, edited elsewhere or not. A mount point the drive
    // left empty (/mnt/nas, WSL's /mnt/d) is a folder still: its files were
    // last seen on a device of its own, and it is on its parent's now. A
    // folder emptied by hand stays on its device, and its files are gone.
    // The folder may have files of its own, which show while the drive is out.
    // With none of the drive's files away it is a plain folder.
    let mounted_before: bool =
        tx.query_row("SELECT mounted FROM source WHERE id = ?1", [src.id], |r| r.get::<_, i64>(0)).unwrap_or(0) != 0;
    let unmounted = mounted_before && mount_now == Some(false) && (scanned.is_empty() || !away.is_empty());
    let source_there = is_dir && !unmounted;
    let mut stats = SyncStats::default();
    noting_change(&tx, src.id, || {
        if !scanned.is_empty()
            && !unmounted
            && let Some(m) = mount_now
            && m != mounted_before
        {
            tx.execute("UPDATE source SET mounted = ?2 WHERE id = ?1", params![src.id, i64::from(m)])?;
        }
        let drives_out = drives_out(&tx, src, &scan, &own_device, &away)?;
        let is_out = |path: &Path| !source_there || drives_out.iter().any(|d| path.starts_with(d));
        // Not one on a drive that is out.
        let gone = {
            let on_disk: HashSet<&Path> = scanned.iter().map(|e| e.path.as_path()).collect();
            let gone = |old: &Path, _, _| !on_disk.contains(old) && !scan.unseen(old) && !is_out(old);
            moves(scanned, &known, &on_disk, gone)
        };
        note_found(&tx, src, ignore_case, &scan, &mut known, &gone, &mut stats)?;
        note_away(&tx, &scan, known, is_out, &mut stats)
    })?;
    tx.commit()?;
    stats.unreadable = scan.unreadable.len();
    Ok(Some(stats))
}

#[cfg(test)]
mod tests {
    use super::super::tests::tmpdb;
    use super::*;

    /// A file moved to another folder of its drive while that was out is found there, with its
    /// marks.
    #[test]
    fn a_file_moved_while_its_drive_was_out_keeps_its_marks() {
        let (d, mut c) = tmpdb();
        let photos = d.0.join("photos");
        std::fs::create_dir_all(photos.join("a")).unwrap();
        std::fs::write(photos.join("a/x.jpg"), b"x").unwrap();
        add_source(&c, &photos).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        let drive = d.0.join("drive");
        std::fs::rename(&photos, &drive).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert!(present_items(&c).unwrap().is_empty());
        std::fs::rename(drive.join("a"), drive.join("b")).unwrap();
        std::fs::rename(&drive, &photos).unwrap();
        sync_source(&mut c, &src).unwrap();
        let now = present_items(&c).unwrap();
        assert_eq!((now.len(), now[0].id, now[0].path.ends_with("b/x.jpg")), (1, id, true));
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// A folder with a backslash in its name is not in the one whose name comes before that.
    #[cfg(unix)]
    #[test]
    fn a_renamed_folder_takes_no_other_along() {
        let (_d, c) = tmpdb();
        let (one, other) = (Path::new("/p/Books"), Path::new("/p/Books\\old"));
        for hidden in [one.join("in"), other.to_path_buf()] {
            set_excluded(&c, &hidden, true).unwrap();
        }
        rename_folder(&c, one, Path::new("/p/Comics")).unwrap();
        assert_eq!(excluded(&c).unwrap(), [other, Path::new("/p/Comics/in")]);
    }

    /// Every comic of a folder renamed keeps its layout, and so does the folder, whether in case
    /// only or not, and whether one of them is opened before the scan.
    #[test]
    fn each_comic_of_a_renamed_folder_keeps_its_layout() {
        for (to, opened_first) in [("VOLUMES", false), ("VOLUMES", true), ("Read", false), ("Read", true)] {
            let (d, mut c) = tmpdb();
            let root = d.0.join("media");
            std::fs::create_dir_all(root.join("Volumes")).unwrap();
            let root = root.canonicalize().unwrap();
            let names = ["a.cbz", "b.cbz", "c.cbz"];
            names.iter().for_each(|n| std::fs::write(root.join("Volumes").join(n), n).unwrap());
            add_source(&c, &root).unwrap();
            let src = sources(&c).unwrap().remove(0);
            sync_source_with(&mut c, &src, true).unwrap();
            let all = |dir: &str| [vec![root.join(dir)], names.map(|n| root.join(dir).join(n)).to_vec()].concat();
            for (bits, path) in all("Volumes").iter().enumerate() {
                set_layout(&c, path, Some(bits as i64)).unwrap();
            }
            std::fs::rename(root.join("Volumes"), root.join(to)).unwrap();
            if opened_first {
                add_file_with(&c, &src, &root.join(to).join("a.cbz"), true).unwrap();
            }
            let stats = sync_source_with(&mut c, &src, true).unwrap();
            assert_eq!((stats.added, stats.missing), (0, 0), "{to} {opened_first}");
            let kept: Vec<_> = {
                let of = |p: &PathBuf| {
                    let sql = "SELECT bits FROM book_layout WHERE path = ?1";
                    c.query_row(sql, [path_blob(p)], |r| r.get::<_, i64>(0)).optional().unwrap()
                };
                all(to).iter().map(of).collect()
            };
            assert_eq!(kept, [Some(0), Some(1), Some(2), Some(3)], "{to} {opened_first}");
        }
    }

    /// What a scan makes of files renamed and moved, some of them alike.
    #[test]
    fn moved_files_are_told_from_their_like() {
        let (d, mut c) = tmpdb();
        let root = d.0.join("media");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        // All of one size and time, as unpacked from an archive.
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        };
        let mv = |from: &str, to: &str| {
            std::fs::create_dir_all(root.join(to).parent().unwrap()).unwrap();
            std::fs::rename(root.join(from), root.join(to)).unwrap();
        };
        add_source(&c, &root).unwrap();
        let src = sources(&c).unwrap().remove(0);
        for name in ["Old/cover.jpg", "Old/hidden/1.jpg", "Old/open/1.jpg", "A/2.jpg", "B/2.jpg", "Secret/3.jpg"] {
            write(name, "same");
        }
        write("Secret/4.jpg", "same");
        write("gone.jpg", "x");
        sync_source(&mut c, &src).unwrap();
        let ids = |c: &Connection| -> HashMap<String, i64> {
            let name = |p: &Path| p.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
            present_items(c).unwrap().iter().map(|e| (name(&e.path), e.id)).collect()
        };
        let was = ids(&c);
        for dir in ["Old/hidden", "Secret"] {
            set_excluded(&c, &root.join(dir), true).unwrap();
        }
        // A folder that went whole takes along what is alike in it.
        mv("Old", "New");
        // One that went to two places takes its own settings to neither.
        mv("Secret/3.jpg", "X/3.jpg");
        mv("Secret/4.jpg", "Y/4.jpg");
        std::fs::remove_dir(root.join("Secret")).unwrap();
        // Gone from A, and like the one in B.
        std::fs::remove_file(root.join("A/2.jpg")).unwrap();
        std::fs::remove_file(root.join("gone.jpg")).unwrap();
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!((stats.renamed.len(), stats.added, stats.missing), (5, 0, 2), "{stats:?}");
        let now = ids(&c);
        for (from, to) in [
            ("Old/cover.jpg", "New/cover.jpg"),
            ("Old/hidden/1.jpg", "New/hidden/1.jpg"),
            ("Old/open/1.jpg", "New/open/1.jpg"),
            ("Secret/3.jpg", "X/3.jpg"),
        ] {
            assert_eq!(was[from], now[to], "{from}");
        }
        let excluded = excluded(&c).unwrap();
        assert!(excluded.contains(&root.join("New/hidden")), "{excluded:?}");
        assert!(!excluded.iter().any(|d| d.ends_with("X") || d.ends_with("Y")), "{excluded:?}");
        // A copy of the one in B is not the one deleted before. One with nothing like it is back.
        write("C/2.jpg", "same");
        write("again/gone.jpg", "x");
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!((stats.renamed.len(), stats.added), (1, 1), "{stats:?}");
        assert_eq!(ids(&c)["again/gone.jpg"], was["gone.jpg"]);
    }

    /// A file goes where another one of its name was, which was deleted before. It is
    /// itself there, with its stars, and none of those the other one had.
    #[test]
    fn a_file_moves_to_where_another_was() {
        let (d, mut c) = tmpdb();
        let root = d.0.join("media");
        for (name, text) in [("A/photo.jpg", "the one that moves"), ("B/photo.jpg", "another")] {
            std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
            std::fs::write(root.join(name), text).unwrap();
        }
        let root = root.canonicalize().unwrap();
        add_source(&c, &root).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = |c: &Connection, name: &str| {
            present_items(c).unwrap().iter().find(|e| e.path == root.join(name)).map(|e| e.id)
        };
        let (moves, other) = (id(&c, "A/photo.jpg").unwrap(), id(&c, "B/photo.jpg").unwrap());
        crate::db::set_rating(&c, moves, 5).unwrap();
        crate::db::set_rating(&c, other, 1).unwrap();
        std::fs::remove_file(root.join("B/photo.jpg")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::rename(root.join("A/photo.jpg"), root.join("B/photo.jpg")).unwrap();
        // Opened from outside before a scan finds it, or found by one.
        let tx = c.transaction().unwrap();
        add_file_with(&tx, &src, &root.join("B/photo.jpg"), false).unwrap();
        assert_eq!(id(&tx, "B/photo.jpg"), Some(moves));
        assert_eq!(crate::db::ratings(&tx).unwrap(), HashMap::from([(moves, 5)]));
        drop(tx);
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!((stats.renamed.len(), stats.added), (1, 0), "{stats:?}");
        assert_eq!(stats.moved_onto, [root.join("B/photo.jpg")]);
        assert_eq!(id(&c, "B/photo.jpg"), Some(moves));
        assert_eq!(crate::db::ratings(&c).unwrap(), HashMap::from([(moves, 5)]));
    }

    /// How long a folder of 100,000 files takes to follow to its new name. Run by hand.
    #[test]
    #[ignore = "a measurement"]
    fn measure_a_large_folder_renamed() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let scan = |name: &str| {
            let file = |n: u64| Entry {
                id: 0,
                path: src.path.join(name).join(format!("{}/IMG_{n:06}.jpg", n / 500)),
                kind: Kind::Image,
                size: 5_000,
                mtime: 1_700_000_000,
                mtime_ns: 1,
            };
            media::Scan { entries: (0..100_000).map(file).collect(), ..Default::default() }
        };
        for name in ["old", "old", "new", "other"] {
            let at = std::time::Instant::now();
            let stats = sync_scan(&mut c, &src, false, scan(name), &|_| None).unwrap();
            println!("{name}: {:?}, renamed {}, added {}", at.elapsed(), stats.renamed.len(), stats.added);
        }
    }

    #[test]
    fn an_unreadable_folder_keeps_its_items_and_a_removed_disk_hides_them() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        std::fs::write(folder.join("sub/inner.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 5).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let sub = folder.join("sub");
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o000)).unwrap();
            // Root reads every folder; the check only means something without it.
            if std::fs::read_dir(&sub).is_err() {
                let s = sync_source(&mut c, &src).unwrap();
                assert_eq!((s.missing, s.unreadable), (0, 1));
                assert_eq!(present_items(&c).unwrap().len(), 2, "inner.jpg was not seen, not deleted");
            }
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // A disk taken out: its items go missing, keeping their ratings.
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 2);
        assert!(present_items(&c).unwrap().is_empty());
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed, 2);
        assert_eq!(ratings(&c).unwrap()[&id], 5);
    }

    #[test]
    fn regression_a_new_file_under_a_deleted_files_name_starts_without_its_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"first").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 5).unwrap();
        let path = present_items(&c).unwrap()[0].path.clone();
        set_turn(&c, &path, 1).unwrap();
        set_bookmark(&c, &path, 2, true).unwrap();
        set_crop(&c, &path, true).unwrap();
        // Deleted while its folder is there, then another picture is saved
        // under the same name (an image generator counting from 1 again).
        std::fs::remove_file(folder.join("ComfyUI_00001_.png")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"another picture").unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 1);
        assert!(favorites(&c).unwrap().is_empty(), "the new picture is not a favorite");
        assert!(ratings(&c).unwrap().is_empty(), "the new picture has no stars");
        assert!(turns(&c).unwrap().is_empty(), "nor the old one's turn");
        assert!(bookmarks(&c).unwrap().is_empty(), "nor its bookmarks");
        assert!(crops(&c).unwrap().is_empty(), "nor its margins");
    }

    /// The id of a file dropped for a new one under its name is given back,
    /// for what is known of it to be let go. The new file has one of its own.
    #[test]
    fn a_replaced_file_gives_back_its_id() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"first").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        std::fs::remove_file(folder.join("ComfyUI_00001_.png")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"another picture").unwrap();
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!(stats.replaced_ids, vec![id]);
        assert_ne!(present_items(&c).unwrap()[0].id, id);
    }

    #[test]
    fn a_case_rename_onto_a_name_with_old_marks_still_scans() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let old = present_items(&c).unwrap()[0].path.clone();
        set_turn(&c, &old, 1).unwrap();
        // A turn left under the new name by a file there before (a folder
        // removed keeps turns by path).
        let new = old.with_file_name("PHOTO.jpg");
        set_turn(&c, &new, 3).unwrap();
        std::fs::rename(folder.join("Photo.jpg"), folder.join("PHOTO.jpg")).unwrap();
        sync_source_with(&mut c, &src, true).expect("the scan goes through");
        assert_eq!(turns(&c).unwrap().get(&new), Some(&1), "the file keeps its own turn");
    }

    #[test]
    fn two_files_that_differ_in_case_keep_their_own_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        // A volume that tells case apart (case-sensitive APFS) holds another
        // file beside it, named in capitals. It sorts first. Where the
        // volume ignores case (Windows, macOS by default) there is no such
        // second file to make.
        if folder.join("PHOTO.jpg").exists() {
            return;
        }
        std::fs::write(folder.join("PHOTO.jpg"), b"another").unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.len(), 2);
        let lower = items.iter().find(|e| e.path.ends_with("photo.jpg")).unwrap();
        assert_eq!(lower.id, id, "the file keeps its own row");
        assert_eq!(ratings(&c).unwrap().len(), 1);
    }

    #[test]
    fn a_name_changed_in_case_only_keeps_the_file_on_a_folder_that_ignores_case() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        set_hidden_item(&c, id, true).unwrap();
        // Windows and macOS ignore case, so Explorer renames Photo.jpg to
        // PHOTO.jpg in place.
        std::fs::rename(folder.join("Photo.jpg"), folder.join("PHOTO.jpg")).unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].path.ends_with("PHOTO.jpg"));
        assert_eq!(items[0].id, id, "the same file, with its stars");
        assert_eq!(ratings(&c).unwrap()[&id], 4);
        assert!(hidden_items(&c).unwrap().contains(&id), "and still hidden");
    }

    #[test]
    fn a_file_edited_while_its_disk_was_out_keeps_its_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 4).unwrap();
        // The disk is taken out, the photo edited on another computer, and
        // the disk put back.
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::write(d.0.join("offline/photo.jpg"), b"edited elsewhere").unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap()[0].id, id);
        assert_eq!(favorites(&c).unwrap(), vec![id]);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// A mount point left empty while its drive is out (/mnt/nas, WSL's /mnt/d)
    /// is a folder still. Its files are out, not deleted, and keep their marks
    /// when they come back edited.
    ///
    /// The test sees this through `own_device`. Mounted, the folder is on a
    /// device of its own, and unmounted, on its parent's.
    #[test]
    fn a_files_marks_survive_an_empty_mount_point() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("nas");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let mounted = |_: &Path| Some(true);
        let unmounted = |_: &Path| Some(false);
        sync_scan(&mut c, &src, false, crate::dirs::scan(&src.path), &mounted).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 4).unwrap();
        // Unmounted: the folder stays, empty.
        std::fs::rename(&folder, d.0.join("drive")).unwrap();
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(sync_scan(&mut c, &src, false, crate::dirs::scan(&src.path), &unmounted).unwrap().missing, 1);
        // Edited on another computer, then mounted again.
        std::fs::write(d.0.join("drive/photo.jpg"), b"edited elsewhere").unwrap();
        std::fs::remove_dir(&folder).unwrap();
        std::fs::rename(d.0.join("drive"), &folder).unwrap();
        sync_scan(&mut c, &src, false, crate::dirs::scan(&src.path), &mounted).unwrap();
        assert_eq!(present_items(&c).unwrap()[0].id, id);
        assert_eq!(favorites(&c).unwrap(), vec![id]);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// A folder that was a mount point has its own files under the drive. They
    /// show while the drive is out, and those of the drive keep their marks,
    /// however often the folder is scanned meanwhile.
    ///
    /// The drive is the library folder itself, or one inside it.
    #[test]
    fn marks_survive_a_drive_out_of_a_folder_with_other_files() {
        for inside in [false, true] {
            let (d, mut c) = tmpdb();
            let photos = d.0.join("photos");
            let nas = if inside { photos.join("nas") } else { photos.clone() };
            std::fs::create_dir_all(&nas).unwrap();
            std::fs::write(nas.join("a.jpg"), b"x").unwrap();
            add_source(&c, &photos).unwrap();
            let src = sources(&c).unwrap().remove(0);
            let mount = if inside { src.path.join("nas") } else { src.path.clone() };
            let sync = |c: &mut Connection, mounted: bool| {
                let mut scan = crate::dirs::scan(&src.path);
                if mounted && inside {
                    scan.drives = vec![mount.clone()];
                }
                sync_scan(c, &src, false, scan, &|p| Some(mounted && p == mount)).unwrap()
            };
            let names = |c: &Connection| {
                let items = present_items(c).unwrap();
                items.iter().map(|e| e.path.file_name().unwrap().to_owned()).collect::<Vec<_>>()
            };
            sync(&mut c, true);
            let id = present_items(&c).unwrap()[0].id;
            set_favorite(&c, id, true).unwrap();
            set_rating(&c, id, 4).unwrap();
            std::fs::rename(&nas, d.0.join("drive")).unwrap();
            std::fs::create_dir(&nas).unwrap();
            std::fs::write(nas.join("under.jpg"), b"x").unwrap();
            for _ in 0..3 {
                assert!(sync(&mut c, false).gone.is_empty(), "inside: {inside}");
                assert_eq!(names(&c), ["under.jpg"], "inside: {inside}");
            }
            // Edited on another computer, then mounted again.
            std::fs::write(d.0.join("drive/a.jpg"), b"edited elsewhere").unwrap();
            std::fs::rename(&nas, d.0.join("under")).unwrap();
            std::fs::rename(d.0.join("drive"), &nas).unwrap();
            sync(&mut c, true);
            assert_eq!(names(&c), ["a.jpg"], "inside: {inside}");
            assert_eq!(favorites(&c).unwrap(), vec![id], "inside: {inside}");
            assert_eq!(ratings(&c).unwrap()[&id], 4, "inside: {inside}");
            // Copied off the drive for good, it is a plain folder. A file
            // deleted there is gone.
            sync(&mut c, false);
            std::fs::remove_file(nas.join("a.jpg")).unwrap();
            std::fs::write(nas.join("b.jpg"), b"x").unwrap();
            assert_eq!(sync(&mut c, false).gone.len(), 1, "inside: {inside}");
        }
    }

    /// The folder around a drive is added while the drive is out, and takes the
    /// drive's files over. They keep their marks as before.
    #[test]
    fn marks_survive_a_parent_added_while_the_drive_is_out() {
        let (d, mut c) = tmpdb();
        let nas = d.0.join("photos/nas");
        std::fs::create_dir_all(&nas).unwrap();
        std::fs::write(nas.join("a.jpg"), b"x").unwrap();
        add_source(&c, &nas).unwrap();
        let sync = |c: &mut Connection, mounted: bool| {
            let src = sources(c).unwrap().remove(0);
            let own = |p: &Path| Some(mounted && p.ends_with("nas"));
            sync_scan(c, &src, false, crate::dirs::scan(&src.path), &own).unwrap()
        };
        sync(&mut c, true);
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        std::fs::rename(&nas, d.0.join("drive")).unwrap();
        std::fs::create_dir(&nas).unwrap();
        sync(&mut c, false);
        add_source(&c, &d.0.join("photos")).unwrap();
        sync(&mut c, false);
        std::fs::write(d.0.join("drive/a.jpg"), b"edited elsewhere").unwrap();
        std::fs::remove_dir(&nas).unwrap();
        std::fs::rename(d.0.join("drive"), &nas).unwrap();
        sync(&mut c, true);
        assert_eq!(present_items(&c).unwrap()[0].id, id);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// A drive that takes seconds to answer holds no lock: a star given
    /// meanwhile, on another connection, is written at once.
    #[test]
    fn the_disk_is_asked_without_the_lock_to_write() {
        let (d, mut c) = tmpdb();
        let photos = d.0.join("photos");
        std::fs::create_dir_all(photos.join("nas")).unwrap();
        std::fs::write(photos.join("a.jpg"), b"x").unwrap();
        add_source(&c, &photos).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let mut scan = crate::dirs::scan(&src.path);
        scan.drives = vec![src.path.join("nas")];
        sync_scan(&mut c, &src, false, scan, &|_| None).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        let asked = std::cell::RefCell::new(Vec::new());
        let own = |p: &Path| {
            let other = open(&d.0.join("t.db")).unwrap();
            other.busy_timeout(std::time::Duration::ZERO).unwrap();
            set_rating(&other, id, 4).unwrap();
            asked.borrow_mut().push(p.to_path_buf());
            Some(false)
        };
        sync_scan(&mut c, &src, false, crate::dirs::scan(&src.path), &own).unwrap();
        assert_eq!(asked.into_inner(), [src.path.clone(), src.path.join("nas")]);
    }

    /// The files of a drive mounted at a folder inside the library folder
    /// (Photos/NAS) are away while it is out, whether its folder stays empty or
    /// goes with it.
    ///
    /// A file deleted beside it is gone all the same, and so is one deleted
    /// from the drive while it is in.
    #[test]
    fn marks_survive_a_drive_inside_the_folder_going_out() {
        for folder_stays in [true, false] {
            let (d, mut c) = tmpdb();
            let photos = d.0.join("photos");
            let nas = photos.join("nas");
            std::fs::create_dir_all(nas.join("2026")).unwrap();
            for f in ["here.jpg", "nas/2026/a.jpg", "nas/b.jpg"] {
                std::fs::write(photos.join(f), b"x").unwrap();
            }
            add_source(&c, &photos).unwrap();
            let src = sources(&c).unwrap().remove(0);
            // As the library has it: the temp folder is behind a link on
            // macOS, and Windows gives the path in its verbatim form.
            let photos = src.path.clone();
            let nas = photos.join("nas");
            let sync = |c: &mut Connection, mounted: bool| {
                let mut scan = crate::dirs::scan(&src.path);
                if mounted {
                    scan.drives = vec![nas.clone()];
                }
                let own = |p: &Path| p.exists().then_some(mounted && p == nas);
                sync_scan(c, &src, false, scan, &own).unwrap()
            };
            sync(&mut c, true);
            let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
            assert_eq!(ids.len(), 3);
            for id in &ids {
                set_rating(&c, *id, 4).unwrap();
            }
            // The drive goes out, and the file beside it is deleted.
            std::fs::rename(&nas, d.0.join("drive")).unwrap();
            if folder_stays {
                std::fs::create_dir(&nas).unwrap();
            }
            std::fs::remove_file(photos.join("here.jpg")).unwrap();
            assert_eq!(sync(&mut c, false).missing, 3);
            // Both edited elsewhere, and all three are back.
            std::fs::write(d.0.join("drive/2026/a.jpg"), b"edited elsewhere").unwrap();
            std::fs::write(d.0.join("drive/b.jpg"), b"edited elsewhere").unwrap();
            std::fs::write(photos.join("here.jpg"), b"another file").unwrap();
            if folder_stays {
                std::fs::remove_dir(&nas).unwrap();
            }
            std::fs::rename(d.0.join("drive"), &nas).unwrap();
            sync(&mut c, true);
            let rated = |c: &Connection| {
                let stars = ratings(c).unwrap();
                let items = present_items(c).unwrap();
                let rated = items.iter().filter(|e| stars.contains_key(&e.id));
                rated.map(|e| e.path.strip_prefix(&photos).unwrap().to_path_buf()).collect::<Vec<_>>()
            };
            assert_eq!(rated(&c), [Path::new("nas/2026/a.jpg"), Path::new("nas/b.jpg")], "stays: {folder_stays}");
            // Deleted from the drive while it is in: another file under the
            // name is a new one.
            std::fs::remove_file(nas.join("b.jpg")).unwrap();
            sync(&mut c, true);
            std::fs::write(nas.join("b.jpg"), b"yet another").unwrap();
            sync(&mut c, true);
            assert_eq!(rated(&c), [Path::new("nas/2026/a.jpg")]);
            // Deleted while the drive is out: so is one that comes under its
            // name once the drive has been back without it.
            std::fs::rename(&nas, d.0.join("drive")).unwrap();
            sync(&mut c, false);
            std::fs::remove_file(d.0.join("drive/2026/a.jpg")).unwrap();
            std::fs::rename(d.0.join("drive"), &nas).unwrap();
            sync(&mut c, true);
            std::fs::write(nas.join("2026/a.jpg"), b"a new one of that name").unwrap();
            sync(&mut c, true);
            assert!(rated(&c).is_empty(), "stays: {folder_stays}");
        }
    }

    /// Two rosiers on one library (opened twice from the file manager) both
    /// find a new file. The one that writes second found it known by then, and
    /// its rescan failed on the duplicate path.
    #[test]
    fn two_rosiers_finding_the_same_new_file_both_sync() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"a").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        std::fs::write(folder.join("new.jpg"), b"new").unwrap();
        let (db, other_src) = (d.0.join("t.db"), src.clone());
        AFTER_SCAN.with(|h| {
            h.set(Some(Box::new(move || {
                let mut other = open(&db).unwrap();
                sync_source(&mut other, &other_src).unwrap();
            })));
        });
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 2);
    }

    /// A file made and added by another rosier after this one looked is not
    /// taken for deleted.
    #[test]
    fn a_file_added_since_the_scan_began_stays() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let (db, other_src) = (d.0.join("t.db"), src.clone());
        AFTER_SCAN.with(|h| {
            h.set(Some(Box::new(move || {
                std::fs::write(folder.join("new.jpg"), b"new").unwrap();
                let mut other = open(&db).unwrap();
                sync_source(&mut other, &other_src).unwrap();
            })));
        });
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 0);
        assert_eq!(present_items(&c).unwrap().len(), 2);
    }

    /// The scan saw a video that was still being copied. Added whole before the scan ends, it stays
    /// as it was added, with the place the user is at.
    #[test]
    fn a_file_put_in_since_the_scan_began_is_newer_than_the_scan() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        let film = folder.canonicalize().unwrap().join("a.mp4");
        std::fs::write(&film, b"half").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let db = d.0.join("t.db");
        AFTER_SCAN.with(|h| {
            h.set(Some(Box::new(move || {
                std::fs::write(&film, b"all of it").unwrap();
                let other = open(&db).unwrap();
                add_file(&other, &film).unwrap();
                let id = present_items(&other).unwrap()[0].id;
                set_position(&other, id, &Watch { position: 30.0, at: 1, ..Default::default() }).unwrap();
            })));
        });
        assert!(sync_source(&mut c, &src).unwrap().changed_ids.is_empty());
        assert_eq!(present_items(&c).unwrap()[0].size, 9);
        assert_eq!(watch(&c).unwrap().len(), 1);
    }

    /// A scan that another rosier overtakes each time it is made says so, and the caller scans
    /// again. Overtaken fewer times, it is done.
    #[test]
    fn a_scan_overtaken_each_time_says_so() {
        fn overtake(db: PathBuf, src: Source, left: usize) {
            if left == 0 {
                return;
            }
            AFTER_SCAN.with(|h| {
                h.set(Some(Box::new(move || {
                    let path = src.path.join(format!("new_{left}.jpg"));
                    std::fs::write(&path, b"x").unwrap();
                    add_file(&open(&db).unwrap(), &path).unwrap();
                    overtake(db, src, left - 1);
                })));
            });
        }
        for (times, overtaken) in [(TRIES - 1, false), (TRIES, true)] {
            let (d, mut c) = tmpdb();
            let folder = d.0.join("media");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("a.jpg"), b"a").unwrap();
            add_source(&c, &folder).unwrap();
            let src = sources(&c).unwrap().remove(0);
            overtake(d.0.join("t.db"), src.clone(), times);
            assert_eq!(sync_source(&mut c, &src).unwrap().overtaken, overtaken, "{times} times");
            AFTER_SCAN.with(|h| h.set(None));
            assert!(!sync_source(&mut c, &src).unwrap().overtaken);
            assert_eq!(present_items(&c).unwrap().len(), times + 1);
        }
    }

    /// This scan saw an older version of a video than another rosier, which was done first. What the
    /// user did with the newer one stays. When another picture took the name of a deleted one since,
    /// it does not get the stars of that.
    #[test]
    fn a_scan_overtaken_by_another_is_made_again() {
        for deleted in [false, true] {
            let (d, mut c) = tmpdb();
            let folder = d.0.join("media");
            std::fs::create_dir_all(&folder).unwrap();
            let film = folder.canonicalize().unwrap().join("a.mp4");
            std::fs::write(&film, b"old").unwrap();
            add_source(&c, &folder).unwrap();
            let src = sources(&c).unwrap().remove(0);
            sync_source(&mut c, &src).unwrap();
            set_rating(&c, present_items(&c).unwrap()[0].id, 5).unwrap();
            let (db, other_src, path) = (d.0.join("t.db"), src.clone(), film.clone());
            AFTER_SCAN.with(|h| {
                h.set(Some(Box::new(move || {
                    let mut other = open(&db).unwrap();
                    if deleted {
                        std::fs::remove_file(&path).unwrap();
                        sync_source(&mut other, &other_src).unwrap();
                        return;
                    }
                    std::fs::write(&path, b"the newer one").unwrap();
                    sync_source(&mut other, &other_src).unwrap();
                    let id = present_items(&other).unwrap()[0].id;
                    set_position(&other, id, &Watch { position: 30.0, at: 1, ..Default::default() }).unwrap();
                })));
            });
            sync_source(&mut c, &src).unwrap();
            if deleted {
                assert!(present_items(&c).unwrap().is_empty());
                std::fs::write(&film, b"another one").unwrap();
                sync_source(&mut c, &src).unwrap();
                assert!(ratings(&c).unwrap().is_empty());
            } else {
                assert_eq!(present_items(&c).unwrap()[0].size, 13);
                assert_eq!(watch(&c).unwrap().len(), 1);
            }
            assert_eq!(present_items(&c).unwrap().len(), 1);
        }
    }

    /// The marks are read without a write. A read transaction could not make one after another
    /// rosier has written.
    #[test]
    fn marks_are_read_without_writing() {
        let (_d, c) = tmpdb();
        c.execute_batch("PRAGMA query_only = ON").unwrap();
        assert!(favorites(&c).unwrap().is_empty());
        marked(&c).unwrap();
    }

    /// A broken watch profile in the database does not get into the next one saved.
    #[test]
    fn a_broken_watch_profile_is_not_added_to() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.mp4"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        for broken in [f32::INFINITY, f32::NAN, -1.0] {
            c.execute("DELETE FROM heat", []).unwrap();
            set_heat(&c, id, &[broken, 1.0]).unwrap();
            set_heat(&c, id, &[0.0, 2.0]).unwrap();
            assert_eq!(heat(&c).unwrap()[&id], [0.0, 2.0]);
        }
    }

    /// A sync while another rosier writes waits for it, instead of failing
    /// at once with "database is locked" (rusqlite waits up to 5 s).
    #[test]
    fn a_sync_waits_for_another_rosiers_write() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"a").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let db = d.0.join("t.db");
        let (held, release) = std::sync::mpsc::channel::<()>();
        let writer = std::thread::spawn(move || {
            let mut other = open(&db).unwrap();
            let tx = other.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();
            held.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            tx.commit().unwrap();
        });
        release.recv().unwrap();
        sync_source(&mut c, &src).unwrap();
        writer.join().unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 1);
    }

    #[test]
    fn an_edited_file_forgets_its_shape() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let e = present_items(&c).unwrap().remove(0);
        assert!(set_shape_if_unchanged(&c, &e, (40, 30)).unwrap());
        assert_eq!(shapes(&c).unwrap().get(&e.id), Some(&(40, 30)));
        // Read from another version of the file: not kept.
        assert!(!set_shape_if_unchanged(&c, &Entry { size: e.size + 1, ..e.clone() }, (1, 1)).unwrap());
        assert_eq!(shapes(&c).unwrap().get(&e.id), Some(&(40, 30)));
        // Rewritten (another size): read again.
        std::fs::write(folder.join("photo.jpg"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![e.id]);
        assert_eq!(shapes(&c).unwrap().get(&e.id), None);
    }

    #[test]
    fn an_edited_file_forgets_its_date_taken_and_prompt() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_taken(&c, id, 1_000).unwrap();
        assert!(set_prompt_if_unchanged(&c, &present_items(&c).unwrap()[0], "redfox").unwrap());
        // Unchanged: kept.
        assert!(sync_source(&mut c, &src).unwrap().changed_ids.is_empty());
        assert_eq!(taken(&c).unwrap().get(&id), Some(&1_000));
        assert_eq!(prompts(&c).unwrap().get(&id).map(|(_, p)| &**p), Some("redfox"));
        // Rewritten (another size): read again.
        std::fs::write(folder.join("photo.jpg"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![id]);
        assert_eq!(taken(&c).unwrap().get(&id), None);
        assert!(!prompts(&c).unwrap().contains_key(&id));
    }

    #[test]
    fn a_file_rewritten_within_the_same_second_at_the_same_size_is_edited() {
        use std::time::Duration;
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("a.bmp");
        let write = |bytes: &[u8], ms: u64| {
            std::fs::write(&file, bytes).unwrap();
            let f = std::fs::File::options().write(true).open(&file).unwrap();
            f.set_modified(UNIX_EPOCH + Duration::from_millis(1_000_000 + ms)).unwrap();
        };
        write(b"red", 100);
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_taken(&c, id, 5).unwrap();
        write(b"blu", 700);
        let e = &present_items(&c).unwrap()[0];
        if e.mtime_ns == 0 {
            eprintln!("this file system keeps whole seconds: skipped");
            return;
        }
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![id]);
        assert_eq!(taken(&c).unwrap().get(&id), None, "read again");
        assert_eq!(present_items(&c).unwrap()[0].mtime, 1000);
    }

    #[test]
    fn an_index_from_before_the_nanoseconds_is_filled_in_without_edits() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        let ns = present_items(&c).unwrap()[0].mtime_ns;
        // As an older rosier left it.
        c.execute("UPDATE item SET mtime_ns = 0", []).unwrap();
        set_taken(&c, id, 5).unwrap();
        let stats = sync_source(&mut c, &src).unwrap();
        assert!(stats.changed_ids.is_empty() && stats.changed == 0, "nothing the user did");
        assert_eq!(stats.backfilled, usize::from(ns != 0));
        assert_eq!(stats.is_empty(), ns == 0);
        assert_eq!(taken(&c).unwrap().get(&id), Some(&5), "kept");
        assert_eq!(present_items(&c).unwrap()[0].mtime_ns, ns);
    }

    /// What a scan found is not written to another folder added after the scanned one was taken out
    /// meanwhile, whose number is a new one.
    #[test]
    fn a_scan_is_not_written_to_the_next_folder() {
        let (d, mut c) = tmpdb();
        let (a, b) = (d.0.join("a"), d.0.join("b"));
        for f in [&a, &b] {
            std::fs::create_dir_all(f).unwrap();
        }
        std::fs::write(a.join("a.jpg"), b"x").unwrap();
        add_source(&c, &a).unwrap();
        let src = sources(&c).unwrap().remove(0);
        let (db, other) = (d.0.join("t.db"), b);
        AFTER_SCAN.with(|h| {
            h.set(Some(Box::new(move || {
                let c = open(&db).unwrap();
                remove_source(&c, 1).unwrap();
                add_source(&c, &other).unwrap();
            })));
        });
        assert!(sync_source(&mut c, &src).unwrap().is_empty());
        assert_eq!(sources(&c).unwrap()[0].id, src.id + 1);
        assert!(present_items(&c).unwrap().is_empty());
    }

    #[test]
    fn a_replaced_video_forgets_its_length_and_place() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("clip.webm"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_position(&c, id, &Watch { duration: Some(60.0), position: 30.0, at: 1, ..Default::default() }).unwrap();
        set_heat(&c, id, &[1.0, 2.0]).unwrap();
        set_loop(&c, id, Some((5.0, 9.5))).unwrap();
        // Unchanged, or back from a drive taken out: kept.
        sync_source(&mut c, &src).unwrap();
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(watch(&c).unwrap()[&id].position, 30.0);
        assert_eq!(heat(&c).unwrap()[&id], vec![1.0, 2.0]);
        assert_eq!(loops(&c).unwrap()[&id], (5.0, 9.5));
        // Another video under the same name: neither is its.
        std::fs::write(folder.join("clip.webm"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![id]);
        assert!(watch(&c).unwrap().is_empty());
        assert!(heat(&c).unwrap().is_empty());
        assert!(loops(&c).unwrap().is_empty());
    }

    #[test]
    fn sync_tracks_added_changed_and_missing_files() {
        let (d, mut c) = tmpdb();
        let media = d.0.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("a.jpg"), b"x").unwrap();
        std::fs::write(media.join("b.mp4"), b"y").unwrap();
        add_source(&c, &media).unwrap();
        let src = sources(&c).unwrap().remove(0);
        assert_eq!(sync_source(&mut c, &src).unwrap(), SyncStats { added: 2, ..SyncStats::default() });
        assert!(sync_source(&mut c, &src).unwrap().is_empty());
        // Moved out (to the trash, say) and back: the same row comes back
        // instead of a new one.
        std::fs::rename(media.join("a.jpg"), d.0.join("a.jpg")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        assert_eq!(present_items(&c).unwrap().len(), 1);
        std::fs::rename(d.0.join("a.jpg"), media.join("a.jpg")).unwrap();
        let s = sync_source(&mut c, &src).unwrap();
        assert_eq!((s.added, s.changed), (0, 1));
    }

    /// Only what was deleted is reported gone, once, and as it was. Files of a
    /// folder taken out come back, so theirs is not.
    #[test]
    fn a_deleted_file_is_reported_gone_once_and_a_drive_taken_out_is_not() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"four").unwrap();
        std::fs::write(folder.join("b.mp4"), b"y").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let was = present_items(&c).unwrap().into_iter().find(|e| e.path.ends_with("a.jpg")).unwrap();
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().gone, []);
        // Deleted while the drive was out.
        std::fs::remove_file(d.0.join("offline/a.jpg")).unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().gone, [was]);
        assert_eq!(sync_source(&mut c, &src).unwrap().gone, []);
        std::fs::remove_file(folder.join("b.mp4")).unwrap();
        let gone = sync_source(&mut c, &src).unwrap().gone;
        assert_eq!((gone.len(), gone[0].kind), (1, Kind::Video));
    }

    #[test]
    fn a_file_added_ahead_is_in_the_index_before_the_scan_and_once_after() {
        let (d, mut c) = tmpdb();
        std::fs::create_dir_all(d.0.join("media/sub")).unwrap();
        // Sources are kept canonical (/private/var on macOS).
        let media = d.0.join("media").canonicalize().unwrap();
        std::fs::write(media.join("a.jpg"), b"x").unwrap();
        std::fs::write(media.join("sub/b.jpg"), b"y").unwrap();
        std::fs::write(media.join("notes.txt"), b"z").unwrap();
        add_source(&c, &media).unwrap();
        add_file(&c, &media.join("a.jpg")).unwrap();
        // Not shown by rosier, or outside every source: left out.
        add_file(&c, &media.join("notes.txt")).unwrap();
        add_file(&c, &d.0.join("elsewhere.jpg")).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.iter().map(|e| e.path.clone()).collect::<Vec<_>>(), vec![media.join("a.jpg")]);
        let src = sources(&c).unwrap().remove(0);
        assert_eq!(sync_source(&mut c, &src).unwrap(), SyncStats { added: 1, ..SyncStats::default() });
        assert_eq!(present_items(&c).unwrap().len(), 2);
    }

    /// A folder and a book renamed in case only are still among those opened
    /// last, once and by their new names.
    #[test]
    fn what_was_opened_follows_a_change_of_case() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(folder.join("trip")).unwrap();
        std::fs::create_dir_all(folder.join("all/sub")).unwrap();
        for file in ["trip/a.jpg", "trip/b.jpg", "vol.cbz", "all/sub/a.jpg"] {
            std::fs::write(folder.join(file), b"x").unwrap();
        }
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        for (k, name) in ["trip", "vol.cbz", "Trip"].into_iter().enumerate() {
            set_recent(&c, &src.path.join(name), Some(k as i64)).unwrap();
        }
        set_layout(&c, &src.path.join("trip"), Some(5)).unwrap();
        set_layout(&c, &src.path.join("all"), Some(6)).unwrap();
        for (name, color) in [("trip", 1), ("trip", 3), ("all", 2)] {
            let path = src.path.join(name);
            c.execute("INSERT INTO folder_color (path, color) VALUES (?1, ?2)", params![path_blob(&path), color])
                .unwrap();
        }
        std::fs::rename(folder.join("all"), folder.join("All")).unwrap();
        std::fs::rename(folder.join("trip"), folder.join("Trip")).unwrap();
        std::fs::rename(folder.join("vol.cbz"), folder.join("Vol.cbz")).unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let mut names: Vec<_> = recent(&c).unwrap().into_iter().map(|(p, _)| p).collect();
        names.sort();
        assert_eq!(names, [src.path.join("Trip"), src.path.join("Vol.cbz")]);
        // So is the way its pictures were read.
        let kept = [("Trip", 5), ("All", 6)].map(|(name, bits)| (src.path.join(name), bits));
        assert_eq!(layouts(&c).unwrap(), std::collections::HashMap::from(kept));
        // And its colors.
        let colors = |name: &str| -> Vec<i64> {
            let mut of = c.prepare("SELECT color FROM folder_color WHERE path = ?1 ORDER BY color").unwrap();
            let path = src.path.join(name);
            of.query_map([path_blob(&path)], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!((colors("Trip"), colors("All"), colors("trip")), (vec![1, 3], vec![2], vec![]));
    }

    /// A hidden folder renamed in case only stays hidden.
    #[test]
    fn a_hidden_folder_renamed_in_case_only_stays_hidden() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(folder.join("Private/deep")).unwrap();
        std::fs::write(folder.join("Private/deep/1.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        crate::db::set_excluded(&c, &src.path.join("Private"), true).unwrap();
        assert!(crate::db::visible_items(&c).unwrap().is_empty());
        std::fs::rename(folder.join("Private"), folder.join("PRIVATE")).unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 1);
        assert!(crate::db::visible_items(&c).unwrap().is_empty(), "still hidden");
        assert_eq!(crate::db::excluded(&c).unwrap(), vec![src.path.join("PRIVATE")]);
    }

    /// A file renamed in case only and opened from outside keeps its marks. It was
    /// put in as a new one ahead of the scan, which then found both.
    #[test]
    fn a_file_renamed_in_case_and_opened_at_once_keeps_its_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        std::fs::rename(folder.join("Photo.jpg"), folder.join("PHOTO.jpg")).unwrap();
        add_file_with(&c, &src, &src.path.join("PHOTO.jpg"), true).unwrap();
        assert!(crate::db::visible_item(&c, &src.path.join("PHOTO.jpg")).unwrap().is_some(), "it can show at once");
        sync_source_with(&mut c, &src, true).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.iter().map(|e| e.id).collect::<Vec<_>>(), vec![id]);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// A comic in volumes, whose size and time are those of all of them, read half way.
    fn a_set_read_half_way(d: &Path) -> (Connection, Source, media::Entry) {
        let folder = d.join("media/manga");
        std::fs::create_dir_all(&folder).unwrap();
        let names: Vec<String> = (1..=3).map(|k| format!("story.part{k}.rar")).collect();
        for (name, volume) in names.iter().zip(rosier_media::rarset::tests::rar(rars::ArchiveVersion::Rar50, 4, true)) {
            std::fs::write(folder.join(name), volume).unwrap();
        }
        let mut c = open(&d.join("sets.db")).unwrap();
        add_source(&c, &d.join("media")).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let mut items = present_items(&c).unwrap();
        assert_eq!(items.len(), 1);
        let e = items.remove(0);
        set_rating(&c, e.id, 4).unwrap();
        let w = crate::db::Watch { duration: Some(4.0), position: 2.0, at: 1, finished: false };
        crate::db::set_position(&c, e.id, &w).unwrap();
        (c, src, e)
    }

    /// Moved out of the library and back, and opened before the next scan.
    #[test]
    fn a_comic_in_volumes_opened_when_it_is_back_keeps_its_marks() {
        let d = rosier_media::test_dir::TempDir::new("set-back");
        let (mut c, src, e) = a_set_read_half_way(&d.0);
        let manga = e.path.parent().unwrap();
        std::fs::create_dir_all(d.0.join("media/other")).unwrap();
        std::fs::rename(manga, d.0.join("elsewhere")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::rename(d.0.join("elsewhere"), manga).unwrap();
        assert!(!add_file(&c, &e.path).unwrap(), "the same book");
        assert_eq!(ratings(&c).unwrap().get(&e.id), Some(&4));
        assert!(crate::db::watch(&c).unwrap().contains_key(&e.id));
        assert_eq!(sync_source(&mut c, &src).unwrap().changed, 0, "as the scan has it");
    }

    #[test]
    fn a_comic_in_volumes_keeps_its_place_when_its_folder_changes_case() {
        let d = rosier_media::test_dir::TempDir::new("set-case");
        let (mut c, src, e) = a_set_read_half_way(&d.0);
        std::fs::rename(e.path.parent().unwrap(), d.0.join("media/Manga")).unwrap();
        let stats = sync_source_with(&mut c, &src, true).unwrap();
        assert_eq!((stats.renamed.len(), stats.changed_ids.len()), (1, 0));
        assert!(crate::db::watch(&c).unwrap().contains_key(&e.id));
        assert_eq!(sync_source_with(&mut c, &src, true).unwrap().changed, 0);
    }

    /// A file opened from outside whose drive is back, and which was replaced
    /// meanwhile, keeps its stars and not the place in the one before.
    #[test]
    fn a_file_opened_from_a_drive_that_is_back_has_no_old_place() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.mp4"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let e = present_items(&c).unwrap().remove(0);
        set_rating(&c, e.id, 4).unwrap();
        let w = crate::db::Watch { duration: Some(120.0), position: 30.0, at: 1, finished: false };
        crate::db::set_position(&c, e.id, &w).unwrap();
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::write(d.0.join("offline/a.mp4"), b"another").unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        add_file(&c, &e.path).unwrap();
        let now = crate::db::visible_item(&c, &e.path).unwrap().expect("it can open at once");
        assert_eq!((now.id, now.size), (e.id, 7));
        assert_eq!(ratings(&c).unwrap()[&e.id], 4);
        assert!(!crate::db::watch(&c).unwrap().contains_key(&e.id));
    }
}
