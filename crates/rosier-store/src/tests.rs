use super::learned::{set_duration, set_taken};
use super::removal::set_private;
use super::schema::CLEAN;
use super::*;
use tempfile::TempDir;

pub(super) fn tmpdb() -> (TempDir, Store) {
    let d = tempfile::tempdir().unwrap();
    let c = initialize(&d.path().join("t.db")).unwrap();
    (d, c)
}

pub(super) fn scan(root: &Path) -> media::Scan {
    media::scan(root, &[])
}

pub(super) fn sync_source(conn: &mut Store, src: &Source) -> Result<SyncStats> {
    sync_source_with(conn, src, cfg!(any(windows, target_os = "macos")))
}

pub(super) fn sync_source_with(conn: &mut Store, src: &Source, ignore_case: bool) -> Result<SyncStats> {
    super::sync_source(conn, src, ignore_case, scan)
}

/// The bytes older versions wrote for a Windows path, half a surrogate
/// pair in it or not, read back as the same UTF-16.
/// Explorer renames a folder in case only, and it is added once more.
#[test]
fn a_source_renamed_in_case_keeps_what_was_hidden_in_it() {
    let (_d, c) = tmpdb();
    let (old, now) = (PathBuf::from("/x/Photos"), PathBuf::from("/x/PHOTOS"));
    add_source(&c, &old).unwrap();
    c.sql.execute("INSERT INTO excluded (path) VALUES (?1)", [path_blob(&old.join("private"))]).unwrap();
    for (k, path) in ["private/a.jpg", "b.jpg"].iter().enumerate() {
        let put = "INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (?1, 1, ?2, 0, 1, 1)";
        c.sql.execute(put, params![k as i64 + 1, path_blob(&old.join(path))]).unwrap();
    }
    // A bookmark in a book since deleted, and a folder that only starts the same.
    for path in ["/x/Photos/gone.cbz", "/x/Photos2/other.cbz"] {
        c.sql.execute("INSERT INTO bookmark (path, page) VALUES (?1, 3)", [path_blob(Path::new(path))]).unwrap();
    }
    let mut s = sources(&c).unwrap().remove(0);
    assert!(near_but_case(&s.path, &now) && near_but_case(&s.path, Path::new("/x/photos/trip")));
    assert!(!near_but_case(&s.path, Path::new("/x/Photos2")));
    rename_source_in_case(&c, &mut s, PathBuf::from("/x/other")).unwrap();
    assert_eq!(sources(&c).unwrap()[0].path, old, "another folder");
    rename_source_in_case(&c, &mut s, now.clone()).unwrap();
    assert_eq!((s.path, sources(&c).unwrap()[0].path.clone()), (now.clone(), now.clone()));
    assert_eq!(excluded(&c).unwrap(), [now.join("private")]);
    let seen: Vec<PathBuf> = visible_items(&c).unwrap().into_iter().map(|e| e.path).collect();
    assert_eq!(seen, [now.join("b.jpg")], "at once, before a scan");
    let mut st = c.sql.prepare("SELECT path FROM bookmark ORDER BY path").unwrap();
    let kept: Vec<_> = st.query_map([], |r| Ok(blob_path(r.get(0)?))).unwrap().map(Result::unwrap).collect();
    assert_eq!(kept, [PathBuf::from("/x/PHOTOS/gone.cbz"), PathBuf::from("/x/Photos2/other.cbz")]);
    add_source(&c, &now).unwrap();
    assert_eq!(sources(&c).unwrap().len(), 1);
}

#[test]
fn a_windows_path_reads_back_as_it_was() {
    assert_eq!(wide("C:\\絵 📷.png".as_bytes()), "C:\\絵 📷.png".encode_utf16().collect::<Vec<_>>());
    // U+D800 alone, and U+DFFF alone after a letter.
    assert_eq!(wide(b"\xED\xA0\x80"), [0xD800]);
    assert_eq!(wide(b"a\xED\xBF\xBFb"), [0x61, 0xDFFF, 0x62]);
    // U+D7FF, the last letter before them, is no half.
    assert_eq!(wide("\u{D7FF}".as_bytes()), [0xD7FF]);
    assert_eq!(wide(b"cut\xED\xA0"), [0x63, 0x75, 0x74, 0xFFFD, 0xFFFD]);
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        let name: PathBuf = std::ffi::OsString::from_wide(&[0x61, 0xD83D, 0x62]).into();
        assert_eq!(blob_path(path_blob(&name).to_vec()), name);
    }
}

#[test]
fn a_removed_folder_takes_its_hidden_folders_with_it() {
    let (d, mut c) = tmpdb();
    let folder = d.path().join("Photos");
    std::fs::create_dir_all(folder.join("Work")).unwrap();
    std::fs::write(folder.join("Work/a.jpg"), b"x").unwrap();
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let other = d.path().join("Photos2/Work");
    set_excluded(&c, &src.path.join("Work"), true).unwrap();
    set_excluded(&c, &other, true).unwrap();
    remove_source(&c, src.id).unwrap();
    assert_eq!(excluded(&c).unwrap(), vec![other], "only the other folder's hidden folder stays");
}

/// A folder added in private mode is forgotten at the next start, with what
/// is kept by path under it, when rosier ended without quitting (killed,
/// crashed, power cut).
#[test]
fn a_private_folder_left_by_a_crash_is_forgotten_at_the_next_start() {
    let (d, c) = tmpdb();
    let (private, kept) = (d.path().join("secret"), d.path().join("photos"));
    for f in [&private, &kept] {
        std::fs::create_dir_all(f).unwrap();
        add_source(&c, f).unwrap();
    }
    set_private(&c, &private, true).unwrap();
    // The files are kept by the path the folder is scanned under.
    let inside = rosier_media::media::canonical_or_original(&private);
    let book = inside.join("comic.cbz");
    set_turn(&c, &inside.join("a.jpg"), 1).unwrap();
    set_bookmark(&c, &book, 3, true).unwrap();
    set_layout(&c, &book, Some(1)).unwrap();
    // The next start.
    forget_private_sources(&c).unwrap();
    let left: Vec<PathBuf> = sources(&c).unwrap().into_iter().map(|s| s.path).collect();
    assert_eq!(left, vec![rosier_media::media::canonical_or_original(&kept)]);
    assert!(turns(&c).unwrap().is_empty() && bookmarks(&c).unwrap().is_empty() && layouts(&c).unwrap().is_empty());
    // Added again outside private mode, a folder is the library's.
    add_source(&c, &private).unwrap();
    set_private(&c, &private, true).unwrap();
    set_private(&c, &private, false).unwrap();
    forget_private_sources(&c).unwrap();
    assert_eq!(sources(&c).unwrap().len(), 2);
}

/// The disk fills or rosier is killed between adding a private folder and
/// marking it. The folder is then not there, or it is marked.
#[test]
fn a_private_folder_is_never_added_without_its_mark() {
    let (d, c) = tmpdb();
    let private = d.path().join("secret");
    std::fs::create_dir_all(&private).unwrap();
    c.sql
        .execute_batch(
            "CREATE TRIGGER full BEFORE UPDATE OF private ON source BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
    let _ = add_source_in(&c, &private, true);
    c.sql.execute_batch("DROP TRIGGER full").unwrap();
    forget_private_sources(&c).unwrap();
    assert!(sources(&c).unwrap().is_empty(), "left in the library for good");
    // One a crash left, added again with `rosier add`, is the library's.
    add_source_in(&c, &private, true).unwrap();
    add_source(&c, &private).unwrap();
    forget_private_sources(&c).unwrap();
    assert_eq!(sources(&c).unwrap().len(), 1);
    // The library's own folder, added again in private mode, stays its.
    add_source_in(&c, &private, false).unwrap();
    add_source_in(&c, &private, true).unwrap();
    forget_private_sources(&c).unwrap();
    assert_eq!(sources(&c).unwrap().len(), 1);
}

/// Forgetting a private folder that fails halfway is tried again at the
/// next start, which finds the folder by its row.
#[test]
fn a_private_folder_half_forgotten_is_forgotten_at_the_next_start() {
    let (d, c) = tmpdb();
    let private = d.path().join("secret");
    std::fs::create_dir_all(&private).unwrap();
    add_source_in(&c, &private, true).unwrap();
    let book = rosier_media::media::canonical_or_original(&private).join("comic.cbz");
    set_bookmark(&c, &book, 3, true).unwrap();
    c.sql
        .execute_batch("CREATE TRIGGER full BEFORE DELETE ON bookmark BEGIN SELECT RAISE(ABORT, 'disk full'); END;")
        .unwrap();
    assert!(forget_private_sources(&c).is_err());
    c.sql.execute_batch("DROP TRIGGER full").unwrap();
    forget_private_sources(&c).unwrap();
    assert!(sources(&c).unwrap().is_empty() && bookmarks(&c).unwrap().is_empty());
}

/// An answer read from the file as it was is not kept for the file written
/// over it in the same second at the same size.
#[test]
fn an_answer_for_the_file_of_a_moment_ago_is_not_kept() {
    let (d, mut c) = tmpdb();
    let folder = d.path().join("media");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), b"x").unwrap();
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    c.sql.execute_batch("UPDATE item SET mtime_ns = 500").unwrap();
    let now = present_items(&c).unwrap().remove(0);
    let before = Entry { mtime_ns: 400, ..now.clone() };
    assert!(!set_shape_if_unchanged(&c, &before, (1, 1)).unwrap());
    assert!(!set_taken_if_unchanged(&c, &before, 1).unwrap());
    assert!(!set_duration_if_unchanged(&c, &before, 1.0).unwrap());
    assert!(shapes(&c).unwrap().is_empty() && taken(&c).unwrap().is_empty() && watch(&c).unwrap().is_empty());
    // Another file under the id, of the same size and time.
    let other = Entry { path: folder.join("b.jpg"), ..now };
    assert!(!set_shape_if_unchanged(&c, &other, (1, 1)).unwrap());
    assert!(!set_taken_if_unchanged(&c, &other, 1).unwrap());
    assert!(!set_duration_if_unchanged(&c, &other, 1.0).unwrap());
    // The file as it is, and one whose nanoseconds are not known.
    for read in [now.clone(), Entry { mtime_ns: 0, ..now }] {
        assert!(set_shape_if_unchanged(&c, &read, (2, 2)).unwrap());
        assert!(set_taken_if_unchanged(&c, &read, 2).unwrap());
        assert!(set_duration_if_unchanged(&c, &read, 2.0).unwrap());
    }
}

#[test]
fn an_items_favorites_are_found_without_reading_them_all() {
    let (_d, c) = tmpdb();
    let plan: String =
        c.sql.query_row("EXPLAIN QUERY PLAN DELETE FROM playlist_item WHERE item_id = 1", [], |r| r.get(3)).unwrap();
    assert!(plan.contains("SEARCH"), "{plan}");
}

#[test]
fn an_older_database_gets_the_nanoseconds_column() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("old.db");
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE item (id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, path BLOB NOT NULL UNIQUE,
             kind INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, missing INTEGER NOT NULL DEFAULT 0);
             INSERT INTO item (source_id, path, kind, size, mtime) VALUES (1, x'2f61', 0, 1, 2);",
        )
        .unwrap();
    }
    let c = open(&path).unwrap();
    assert_eq!(c.sql.query_row("SELECT mtime_ns FROM item", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    drop(c);
    open(&path).expect("opens again once migrated");
}

#[test]
fn read_only_inspection_never_initializes_schema_or_favorites() {
    let (d, c) = tmpdb();
    let ro = open_read_only(&d.path().join("t.db")).unwrap();
    assert!(source_counts(&ro).unwrap().is_empty());
    assert!(counts(&ro).unwrap().iter().all(|(_, n)| *n == 0));
    assert_eq!(c.sql.query_row("SELECT COUNT(*) FROM playlist", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert!(ro.sql.execute("INSERT INTO source (path, added) VALUES (x'61', 0)", []).is_err());
    let empty = d.path().join("empty.db");
    Connection::open(&empty).unwrap();
    let ro = open_read_only(&empty).unwrap();
    assert!(counts(&ro).is_err());
    assert_eq!(ro.sql.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn excluded_folders_round_trip() {
    let (_d, c) = tmpdb();
    let p = std::path::Path::new("/media/x/sub");
    set_excluded(&c, p, true).unwrap();
    set_excluded(&c, p, true).unwrap();
    assert_eq!(excluded(&c).unwrap(), vec![p.to_path_buf()]);
    set_excluded(&c, p, false).unwrap();
    assert!(excluded(&c).unwrap().is_empty());
}

#[test]
fn watch_keeps_length_and_position_apart() {
    let (d, mut c) = tmpdb();
    let media = d.path().join("m");
    std::fs::create_dir_all(&media).unwrap();
    for n in ["a.mp4", "b.mp4"] {
        std::fs::write(media.join(n), b"x").unwrap();
    }
    add_source(&c, &media).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
    set_duration(&c, ids[0], 120.0).unwrap();
    // A position saved without a length keeps the one already known.
    set_position(&c, ids[0], &Watch { duration: None, position: 30.0, at: 7, finished: false }).unwrap();
    set_position(&c, ids[1], &Watch { duration: Some(60.0), position: 12.5, at: 9, finished: true }).unwrap();
    // And a length read later keeps the position.
    set_duration(&c, ids[1], 61.0).unwrap();
    let w = watch(&c).unwrap();
    assert_eq!(w[&ids[0]], Watch { duration: Some(120.0), position: 30.0, at: 7, finished: false });
    assert_eq!(w[&ids[1]], Watch { duration: Some(61.0), position: 12.5, at: 9, finished: true });
    set_heat(&c, ids[0], &[0.0, 1.5, 3.25]).unwrap();
    assert_eq!(heat(&c).unwrap()[&ids[0]], vec![0.0, 1.5, 3.25]);
    remove_source(&c, src.id).unwrap();
    assert!(watch(&c).unwrap().is_empty(), "removing the source forgets its videos");
    assert!(heat(&c).unwrap().is_empty());
}

/// RAW files whose date rosier could not read are looked at again, once.
#[test]
fn dates_that_could_not_be_read_are_read_again() {
    let (d, mut c) = tmpdb();
    let folder = d.path().join("media");
    std::fs::create_dir_all(&folder).unwrap();
    for file in ["a.CR3", "b.raf", "c.nef", "d.orf"] {
        std::fs::write(folder.join(file), b"x").unwrap();
    }
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let undated = |c: &Store| {
        for e in present_items(c).unwrap() {
            set_taken(c, e.id, if e.path.ends_with("d.orf") { 5 } else { 0 }).unwrap();
        }
    };
    let dated = |c: &Store| {
        let taken = taken(c).unwrap();
        let items = present_items(c).unwrap().into_iter().filter(|e| taken.contains_key(&e.id));
        let mut names: Vec<_> = items.map(|e| e.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    undated(&c);
    c.sql.execute_batch("PRAGMA user_version = 0").unwrap();
    let c = open(&d.path().join("t.db")).unwrap();
    assert_eq!(dated(&c), ["c.nef", "d.orf"]);
    undated(&c);
    assert_eq!(dated(&open(&d.path().join("t.db")).unwrap()).len(), 4, "once");
}

/// A tag has the files it was put on, follows its new name, and goes from a file with the
/// file. One onto the name of another leaves one tag with the files of both.
#[test]
fn tags_are_kept_with_their_files() {
    use rosier_core::TagChange as Change;
    let (d, mut c) = tmpdb();
    let folder = d.path().join("media");
    std::fs::create_dir_all(&folder).unwrap();
    for file in ["a.png", "b.png", "c.png"] {
        std::fs::write(folder.join(file), file).unwrap();
    }
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
    let put = |c: &Store, id: i64, name: &str, on: bool| {
        change_tags(c, &Change::Put { id, name: name.into(), on }).unwrap();
    };
    let rename = |c: &Store, from: &str, to: &str| {
        change_tags(c, &Change::Rename { from: from.into(), to: to.into() }).unwrap();
    };
    let of = |all: &[(&str, &[i64])]| -> HashMap<String, HashSet<i64>> {
        all.iter().map(|(name, ids)| (name.to_string(), ids.iter().copied().collect())).collect()
    };
    change_tags(&c, &Change::New { name: "empty".into(), private: false }).unwrap();
    put(&c, ids[0], "owl", true);
    put(&c, ids[1], "owl", true);
    put(&c, ids[1], "owl", true);
    put(&c, ids[2], "bear", true);
    put(&c, 999, "bear", true);
    put(&c, ids[1], "owl", false);
    assert_eq!(tags(&c).unwrap(), of(&[("empty", &[]), ("owl", &[ids[0]]), ("bear", &[ids[2]])]));
    assert!(marked(&c).unwrap().ids.contains(&ids[0]));
    rename(&c, "owl", "Owl");
    rename(&c, "gone", "new");
    rename(&c, "bear", "Owl");
    assert_eq!(tags(&c).unwrap(), of(&[("empty", &[]), ("Owl", &[ids[0], ids[2]])]));
    // A renamed file keeps it, and one that is gone for another of its name does not.
    std::fs::rename(folder.join("a.png"), folder.join("z.png")).unwrap();
    sync_source(&mut c, &src).unwrap();
    assert_eq!(tags(&c).unwrap()["Owl"].len(), 2);
    change_tags(&c, &Change::Delete("empty".into())).unwrap();
    remove_source(&c, src.id).unwrap();
    assert_eq!(tags(&c).unwrap(), of(&[("Owl", &[])]), "the tag stays for other files");
}

/// What was kept of the pictures before their settings were is read again, once.
#[test]
fn prompts_kept_without_the_settings_are_read_again() {
    let (d, mut c) = tmpdb();
    let folder = d.path().join("media");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.png"), b"x").unwrap();
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let note = |c: &Store| {
        assert!(set_prompt_if_unchanged(c, &present_items(c).unwrap()[0], "anowl").unwrap());
    };
    for version in 1..=3 {
        note(&c);
        c.sql.execute_batch(&format!("PRAGMA user_version = {version}")).unwrap();
        c = open(&d.path().join("t.db")).unwrap();
        assert!(prompts(&c).unwrap().is_empty(), "from version {version}");
    }
    note(&c);
    assert_eq!(prompts(&open(&d.path().join("t.db")).unwrap()).unwrap().len(), 1, "once");
}

/// A place saved late does not take that of one reached later in another rosier. Seen to its end
/// here, the file is finished all the same.
#[test]
fn a_place_reached_later_stays() {
    let (_dir, c) = tmpdb();
    c.sql.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    let place = |position, at, finished| Watch { duration: None, position, at, finished };
    set_position(&c, 1, &place(20.0, 9, false)).unwrap();
    set_position(&c, 1, &place(10.0, 8, true)).unwrap();
    assert_eq!(watch(&c).unwrap()[&1], place(20.0, 9, true));
    set_position(&c, 1, &place(21.0, 9, false)).unwrap();
    assert_eq!(watch(&c).unwrap()[&1], place(21.0, 9, true));
}

/// While another program reads the database, an old one is not taken for clean.
#[test]
fn a_database_that_is_read_is_cleaned_later() {
    let (_dir, c) = tmpdb();
    c.sql.execute_batch("PRAGMA user_version = 4; PRAGMA busy_timeout = 0").unwrap();
    let version = || c.sql.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
    let other = open(Path::new(c.sql.path().unwrap())).unwrap();
    other.sql.execute_batch("BEGIN; SELECT * FROM source").unwrap();
    clean(&c).unwrap();
    assert_eq!(version(), 4);
    other.sql.execute_batch("COMMIT").unwrap();
    clean(&c).unwrap();
    assert_eq!(version(), CLEAN);
}

/// The parts of a video watched in two rosiers add up to what either saw.
#[test]
fn the_parts_watched_elsewhere_stay() {
    let (_d, c) = tmpdb();
    c.sql
        .execute_batch(
            "INSERT INTO source (id, path, added) VALUES (1, x'2f', 0);
         INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (1, 1, x'2f61', 1, 1, 1);",
        )
        .unwrap();
    set_heat(&c, 1, &[0.0, 2.0, 5.0]).unwrap();
    set_heat(&c, 1, &[1.0, 3.0, 0.0]).unwrap();
    assert_eq!(heat(&c).unwrap()[&1], [1.0, 3.0, 5.0]);
}

/// A change of pages saved late, for the book that was under the name before,
/// leaves the pages of the one there now.
#[test]
fn a_late_change_of_pages_is_not_for_another_book() {
    let (_d, c) = tmpdb();
    c.sql
        .execute_batch(
            "INSERT INTO source (id, path, added) VALUES (1, x'2f', 0);
         INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (1, 1, x'2f61', 2, 20, 2);",
        )
        .unwrap();
    let book = Path::new("/a");
    let of = |size, mtime, page| BookShift { size, mtime, skipped: [page].into(), ..Default::default() };
    let none = |s: &BookShift| BookShift { skipped: Default::default(), ..s.clone() };
    let now = of(20, 2, 4);
    change_shift(&c, book, &none(&now), &now).unwrap();
    let late = of(10, 1, 2);
    change_shift(&c, book, &none(&late), &late).unwrap();
    assert_eq!(shifts(&c).unwrap()[book], now);
}

/// How often the files of the database at `path` have `word` in them.
fn times_in_files(path: &Path, word: &[u8]) -> usize {
    let files = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|f| f.path()).filter(|f| f.is_file());
    let times = |file: PathBuf| {
        let bytes = std::fs::read(file).unwrap();
        bytes.windows(word.len()).filter(|w| *w == word).count()
    };
    files.map(times).sum()
}

/// What private mode forgets is not left in the files of the database either. An older version left
/// it there, and that is cleaned once.
#[test]
fn a_forgotten_private_folder_leaves_nothing_in_the_file() {
    for old in [false, true] {
        let (d, mut c) = tmpdb();
        if old {
            c.sql.execute_batch("PRAGMA secure_delete = OFF; PRAGMA user_version = 4;").unwrap();
        }
        let dir = d.path().join("zebra");
        std::fs::create_dir_all(&dir).unwrap();
        (0..40).for_each(|k| std::fs::write(dir.join(format!("zebra-{k}.png")), b"x").unwrap());
        add_source_in(&c, &dir, true).unwrap();
        let source = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &source).unwrap();
        assert_eq!(visible_items(&c).unwrap().len(), 40);
        set_bookmark(&c, &source.path.join("zebra-1.cbz"), 1, true).unwrap();
        forget_private_source(&c, &source.path).unwrap();
        let path = PathBuf::from(c.sql.path().unwrap());
        empty_log(&c).unwrap();
        assert_eq!(times_in_files(&path, b"zebra") > 0, old);
        clean(&c).unwrap();
        assert_eq!(times_in_files(&path, b"zebra"), 0);
    }
}

/// The tables a database has, once a folder was added in private mode, are the ones `TABLES` says, and no other: a new one is said there, with what it
/// holds.
#[test]
fn the_tables_of_a_database_are_the_ones_said() {
    let (d, mut c) = tmpdb();
    let all = |c: &Store| -> Vec<String> {
        let mut st =
            c.sql.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").unwrap();
        let mut names: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        names.sort();
        names
    };
    let said = |put_by: bool| -> Vec<String> {
        let mut names: Vec<String> = tables::TABLES
            .iter()
            .filter(|t| put_by || t.holds != tables::Holds::PutBy)
            .map(|t| t.name.to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(all(&c), said(false), "a new database");
    let private = d.path().join("private");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("a.png"), "a").unwrap();
    add_source_in(&c, &private, true).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    assert_eq!(all(&c), said(true), "with a folder added in private mode");
}

#[test]
fn a_crashed_writer_keeps_only_acknowledged_changes() {
    use rosier_core::{MarkKind, MarkUpdate, Stars};
    const CHILD: &str = "ROSIER_TEST_CRASH_AFTER_COMMIT";
    if let Some(path) = std::env::var_os(CHILD) {
        let db = open(Path::new(&path)).unwrap();
        let version = mark_version(&db, 1, MarkKind::Stars).unwrap().unwrap();
        update_mark(&db, version, MarkUpdate::Stars(Stars::new(4))).unwrap();
        let tx = db.immediate().unwrap();
        set_rating(&tx, 1, 1).unwrap();
        // Exit without running destructors, leaving the transaction open.
        std::process::exit(86);
    }
    let (dir, mut db) = tmpdb();
    let folder = dir.path().join("media");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), b"x").unwrap();
    add_source(&db, &folder).unwrap();
    let source = sources(&db).unwrap().remove(0);
    sync_source(&mut db, &source).unwrap();
    let version = db.data_version().unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::a_crashed_writer_keeps_only_acknowledged_changes"])
        .env(CHILD, db.database_path())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(86));
    assert_ne!(db.data_version().unwrap(), version);
    assert_eq!(ratings(&db).unwrap()[&1], 4);
    assert_eq!(mark_version(&db, 1, MarkKind::Stars).unwrap().unwrap().revision, 1);
    set_favorite(&db, 1, true).unwrap();
    assert!(empty_log(&db).unwrap());
    let check: String = db.sql.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
    assert_eq!(check, "ok");
    assert!(db.sql.prepare("PRAGMA foreign_key_check").unwrap().query([]).unwrap().next().unwrap().is_none());
}

#[test]
fn conditional_marks_are_independent_and_a_clear_cannot_reuse_the_revision() {
    use rosier_core::{Conflict, MarkKind, MarkUpdate, Stars};
    let (dir, mut db) = tmpdb();
    let folder = dir.path().join("media");
    std::fs::create_dir(&folder).unwrap();
    let film = folder.join("a.mp4");
    std::fs::write(&film, b"x").unwrap();
    add_source(&db, &folder).unwrap();
    let source = sources(&db).unwrap().remove(0);
    sync_source(&mut db, &source).unwrap();
    let other = open(db.database_path()).unwrap();
    let version = |kind| mark_version(&other, 1, kind).unwrap().unwrap();
    let pos = version(MarkKind::Position);
    let heart = version(MarkKind::Favorite);
    let stars = version(MarkKind::Stars);
    let save = |position, at| MarkUpdate::Position(Watch { position, at, ..Watch::default() });
    let later = update_mark(&db, pos, save(60., 10)).unwrap();
    set_rating(&db, 1, 5).unwrap();
    let on = update_mark(&other, heart, MarkUpdate::Favorite(true)).unwrap();
    let off = update_mark(&other, on, MarkUpdate::Favorite(false)).unwrap();
    let conflict =
        |expected, edit| update_mark(&other, expected, edit).unwrap_err().downcast::<Conflict>().unwrap().current;
    assert_eq!(conflict(heart, MarkUpdate::Favorite(true)), Some(off));
    assert_eq!(conflict(stars, MarkUpdate::Stars(Stars::new(3))), Some(version(MarkKind::Stars)));
    assert_eq!(conflict(pos, save(90., 11)), Some(later));
    let rewind = update_mark(&other, later, save(15., 9)).unwrap();
    assert_eq!(watch(&db).unwrap()[&1].position, 15.);
    std::fs::write(&film, b"changed").unwrap();
    sync_source(&mut db, &source).unwrap();
    assert_eq!(conflict(rewind, save(80., 99)), Some(version(MarkKind::Position)));
    assert!(watch(&db).unwrap().is_empty());
    std::fs::remove_file(&film).unwrap();
    sync_source(&mut db, &source).unwrap();
    std::fs::write(&film, b"new").unwrap();
    sync_source(&mut db, &source).unwrap();
    assert_eq!(conflict(rewind, save(80., 99)), None);
    assert!(mark_revisions(&db).unwrap().is_empty());
    assert_ne!(present_items(&db).unwrap()[0].id, 1);
}

#[test]
fn a_scan_cannot_be_redirected_or_commit_after_its_exclusions_change() {
    let (dir, mut db) = tmpdb();
    for name in ["one", "two"] {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("x.jpg"), b"x").unwrap();
        add_source(&db, &root).unwrap();
    }
    let s = sources(&db).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let look = look_until(&db, &s[0], &[], &stop).unwrap().unwrap();
    assert!(write_look(&mut db, &s[1], look).is_err());
    let look = look_until(&db, &s[0], &[], &stop).unwrap().unwrap();
    set_excluded(&open(db.database_path()).unwrap(), &s[0].path.join("hide"), true).unwrap();
    assert!(write_look(&mut db, &s[0], look).unwrap().is_none());
    assert!(present_items(&db).unwrap().is_empty());
}
