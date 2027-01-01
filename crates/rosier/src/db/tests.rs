use super::learned::{set_duration, set_taken};
use super::places::set_shift;
use super::removal::set_private;
use super::scan::sync_source_with;
use super::*;
use crate::page_shift::BookShift;
use rosier_media::test_dir::TempDir;

/// The bytes older versions wrote for a Windows path, half a surrogate
/// pair in it or not, read back as the same UTF-16.
/// Explorer renames a folder in case only, and it is added once more.
#[test]
fn a_source_renamed_in_case_keeps_what_was_hidden_in_it() {
    let (_d, c) = tmpdb();
    let (old, now) = (PathBuf::from("/x/Photos"), PathBuf::from("/x/PHOTOS"));
    add_source(&c, &old).unwrap();
    c.execute("INSERT INTO excluded (path) VALUES (?1)", [path_blob(&old.join("private"))]).unwrap();
    for (k, path) in ["private/a.jpg", "b.jpg"].iter().enumerate() {
        let put = "INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (?1, 1, ?2, 0, 1, 1)";
        c.execute(put, params![k as i64 + 1, path_blob(&old.join(path))]).unwrap();
    }
    // A bookmark in a book since deleted, and a folder that only starts the same.
    for path in ["/x/Photos/gone.cbz", "/x/Photos2/other.cbz"] {
        c.execute("INSERT INTO bookmark (path, page) VALUES (?1, 3)", [path_blob(Path::new(path))]).unwrap();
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
    let mut st = c.prepare("SELECT path FROM bookmark ORDER BY path").unwrap();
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
fn the_database_lives_in_a_rosier_folder() {
    assert!(crate::dirs::rosier_data().join("rosier.db").ends_with("rosier/rosier.db"));
}

#[test]
fn regression_parent_source_preserves_items_and_metadata() {
    let (d, mut c) = tmpdb();
    let parent = d.0.join("pictures");
    let child = parent.join("trip");
    std::fs::create_dir_all(&child).unwrap();
    // Sources are stored canonical (/private/var on macOS, \\?\ on Windows).
    let (parent, child) = (parent.canonicalize().unwrap(), child.canonicalize().unwrap());
    std::fs::write(child.join("a.jpg"), b"a").unwrap();
    add_source(&c, &child).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let id = present_items(&c).unwrap()[0].id;
    set_favorite(&c, id, true).unwrap();
    set_rating(&c, id, 4).unwrap();
    set_position(&c, id, &Watch { duration: Some(60.0), position: 12.0, at: 7, ..Default::default() }).unwrap();
    set_heat(&c, id, &[1.0, 2.0]).unwrap();
    std::fs::write(parent.join("b.jpg"), b"b").unwrap();
    add_source(&c, &parent).unwrap();
    let all = sources(&c).unwrap();
    let src = all.iter().find(|s| s.path == parent).unwrap();
    sync_source(&mut c, src).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(present_items(&c).unwrap().len(), 2);
    assert_eq!(present_items(&c).unwrap().iter().find(|e| e.path == child.join("a.jpg")).unwrap().id, id);
    assert_eq!(favorites(&c).unwrap(), vec![id]);
    assert_eq!(ratings(&c).unwrap()[&id], 4);
    assert_eq!(watch(&c).unwrap()[&id].position, 12.0);
    assert_eq!(heat(&c).unwrap()[&id], vec![1.0, 2.0]);
}

pub(super) fn tmpdb() -> (TempDir, Connection) {
    let d = TempDir::new("db");
    let c = open(&d.0.join("t.db")).unwrap();
    (d, c)
}

#[test]
fn a_removed_folder_takes_its_hidden_folders_with_it() {
    let (d, mut c) = tmpdb();
    let folder = d.0.join("Photos");
    std::fs::create_dir_all(folder.join("Work")).unwrap();
    std::fs::write(folder.join("Work/a.jpg"), b"x").unwrap();
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let other = d.0.join("Photos2/Work");
    set_excluded(&c, &src.path.join("Work"), true).unwrap();
    set_excluded(&c, &other, true).unwrap();
    remove_source(&c, src.id).unwrap();
    assert_eq!(excluded(&c).unwrap(), vec![other], "only the other folder's hidden folder stays");
}

/// A folder looked at in private mode, and then the one around it, both have back what they
/// had before the mode.
#[test]
fn a_folder_around_a_private_one_leaves_what_that_had() {
    let (d, c) = tmpdb();
    let outer = d.0.join("outer");
    let inner = outer.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    let (outer, inner) = (outer.canonicalize().unwrap(), inner.canonicalize().unwrap());
    let (book, other) = (inner.join("b.cbz"), outer.join("a.cbz"));
    set_bookmark(&c, &book, 1, true).unwrap();
    set_bookmark(&c, &other, 3, true).unwrap();
    add_source_in(&c, &inner, true).unwrap();
    set_bookmark(&c, &book, 1, false).unwrap();
    set_bookmark(&c, &book, 2, true).unwrap();
    add_source_in(&c, &outer, true).unwrap();
    forget_private_source(&c, &outer).unwrap();
    let now = bookmarks(&c).unwrap();
    assert_eq!((now[&book].iter().collect::<Vec<_>>(), now[&other].iter().collect::<Vec<_>>()), (vec![&1], vec![&3]));
}

/// What a folder had in the library is back once private mode forgets it, but for a folder in
/// it that was added for good since. That keeps what it has by then.
#[test]
fn a_folder_kept_from_private_mode_keeps_its_marks_as_they_are() {
    let (d, c) = tmpdb();
    let outer = d.0.join("outer");
    let inner = outer.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    let (outer, inner) = (outer.canonicalize().unwrap(), inner.canonicalize().unwrap());
    let books = [outer.join("a.cbz"), inner.join("b.cbz")];
    books.iter().for_each(|b| set_bookmark(&c, b, 1, true).unwrap());
    add_source_in(&c, &outer, true).unwrap();
    add_source_in(&c, &inner, false).unwrap();
    for b in &books {
        set_bookmark(&c, b, 1, false).unwrap();
        set_bookmark(&c, b, 2, true).unwrap();
    }
    forget_private_source(&c, &outer).unwrap();
    let now = bookmarks(&c).unwrap();
    let pages = |b: &PathBuf| now[b].iter().copied().collect::<Vec<_>>();
    assert_eq!(books.each_ref().map(pages), [[1], [2]]);
}

/// A folder added in private mode is forgotten at the next start, with what
/// is kept by path under it, when rosier ended without quitting (killed,
/// crashed, power cut).
#[test]
fn a_private_folder_left_by_a_crash_is_forgotten_at_the_next_start() {
    let (d, c) = tmpdb();
    let (private, kept) = (d.0.join("secret"), d.0.join("photos"));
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

/// A folder added for good inside a private one keeps its files and
/// bookmarks when its name changes in case before the private one goes.
#[test]
fn a_kept_folder_renamed_in_case_is_kept() {
    let (d, mut c) = tmpdb();
    let secret = rosier_media::media::canonical_or_original(&d.0).join("secret");
    std::fs::create_dir_all(secret.join("Keep")).unwrap();
    std::fs::write(secret.join("Keep/a.jpg"), b"x").unwrap();
    add_source_in(&c, &secret, true).unwrap();
    add_source(&c, &secret.join("Keep")).unwrap();
    let src = sources(&c).unwrap()[0].clone();
    sync_source_with(&mut c, &src, true).unwrap();
    let id = present_items(&c).unwrap()[0].id;
    set_turn(&c, &secret.join("Keep/a.jpg"), 1).unwrap();
    std::fs::rename(secret.join("Keep"), secret.join("KEEP")).unwrap();
    assert_eq!(sync_source_with(&mut c, &src, true).unwrap().renamed.len(), 1);
    forget_private_sources(&c).unwrap();
    let left: Vec<PathBuf> = sources(&c).unwrap().into_iter().map(|s| s.path).collect();
    assert_eq!(left, vec![secret.join("KEEP")]);
    assert_eq!(present_items(&c).unwrap()[0].id, id);
    assert!(turns(&c).unwrap().contains_key(&secret.join("KEEP/a.jpg")));
}

/// A private folder taken out by hand is not forgotten once more at quit,
/// with what was made in a folder added since.
#[test]
fn a_private_folder_taken_out_takes_nothing_later() {
    let (d, c) = tmpdb();
    let outer = rosier_media::media::canonical_or_original(&d.0).join("secret");
    let (sub, keep) = (outer.join("sub"), outer.join("sub/Keep"));
    std::fs::create_dir_all(&keep).unwrap();
    add_source_in(&c, &sub, true).unwrap();
    remove_source(&c, sources(&c).unwrap()[0].id).unwrap();
    add_source_in(&c, &outer, true).unwrap();
    add_source(&c, &keep).unwrap();
    set_bookmark(&c, &keep.join("a.cbz"), 3, true).unwrap();
    for private in [&sub, &outer] {
        forget_private_source(&c, private).unwrap();
    }
    assert_eq!(sources(&c).unwrap()[0].path, keep);
    assert_eq!(bookmarks(&c).unwrap().len(), 1);
}

/// Databases made by released versions, v0.1.0 and v0.15.0, with a folder,
/// a file and what the user did to it.
///
/// All of it is there once this version has opened them, and a start does
/// not take the folder for one added in private mode.
#[test]
fn a_released_versions_database_keeps_everything() {
    for (version, schema) in [
        ("0.1.0", include_str!("../../../../tests/fixtures/schema-v0.1.0.sql")),
        ("0.15.0", include_str!("../../../../tests/fixtures/schema-v0.15.0.sql")),
    ] {
        let d = TempDir::new("db");
        let path = d.0.join("old.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(schema).unwrap();
            c.execute_batch(
                "INSERT INTO source (id, path, added) VALUES (3, x'2f61', 1);
                 INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (7, 3, x'2f612f62', 1, 10, 20);
                 INSERT INTO playlist (id, name, created) VALUES (1, 'favorites', 1);
                 INSERT INTO playlist_item (playlist_id, item_id, position) VALUES (1, 7, 0);",
            )
            .unwrap();
            if version != "0.1.0" {
                c.execute_batch(
                    "INSERT INTO rating (item_id, stars) VALUES (7, 4);
                     INSERT INTO watch (item_id, duration, position, at) VALUES (7, 60, 30, 5);",
                )
                .unwrap();
            }
        }
        // `rosier list` only looks, before anything brought it up to date.
        {
            let c = open_read_only(&path).unwrap();
            assert!(private_elsewhere(&c, &[]).unwrap().is_empty(), "{version}");
            let counts: Vec<_> = source_counts(&c).unwrap().iter().map(|s| (s.present, s.missing)).collect();
            assert_eq!(counts, [(1, 0)], "{version}");
            assert!(!has_column(&c, "source", "private").unwrap(), "{version}: not written to");
        }
        for start in ["first", "second"] {
            let c = open(&path).unwrap_or_else(|e| panic!("{version}, {start} start: {e:#}"));
            forget_private_sources(&c).unwrap();
            let found = sources(&c).unwrap();
            assert_eq!(found.len(), 1, "{version}, {start} start");
            assert_eq!((found[0].id, found[0].path.as_path()), (3, Path::new("/a")));
            assert_eq!(present_items(&c).unwrap()[0].id, 7);
            assert_eq!(favorites(&c).unwrap(), vec![7]);
            if version != "0.1.0" {
                assert_eq!(ratings(&c).unwrap()[&7], 4);
                assert_eq!(watch(&c).unwrap()[&7].position, 30.0);
            }
            // The columns added since can be written.
            c.execute_batch(
                "UPDATE source SET mounted = 1, private = 0; UPDATE item SET mtime_ns = 5;
                 UPDATE watch SET finished = 1",
            )
            .unwrap();
        }
    }
}

/// The disk fills or rosier is killed between adding a private folder and
/// marking it. The folder is then not there, or it is marked.
#[test]
fn a_private_folder_is_never_added_without_its_mark() {
    let (d, c) = tmpdb();
    let private = d.0.join("secret");
    std::fs::create_dir_all(&private).unwrap();
    c.execute_batch(
        "CREATE TRIGGER full BEFORE UPDATE OF private ON source BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
    )
    .unwrap();
    let _ = add_source_in(&c, &private, true);
    c.execute_batch("DROP TRIGGER full").unwrap();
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

/// A private folder around one of the library's leaves the library's own
/// files and their stars when it is forgotten.
#[test]
fn a_private_folder_around_the_librarys_takes_nothing_with_it() {
    let (d, mut c) = tmpdb();
    let trip = d.0.join("photos/trip");
    std::fs::create_dir_all(&trip).unwrap();
    std::fs::write(trip.join("a.jpg"), b"x").unwrap();
    add_source(&c, &trip).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let id = present_items(&c).unwrap()[0].id;
    set_rating(&c, id, 5).unwrap();
    let book = src.path.join("a.cbz");
    set_bookmark(&c, &book, 3, true).unwrap();
    let around = d.0.join("photos");
    add_source_in(&c, &around, true).unwrap();
    forget_private_sources(&c).unwrap();
    // What the rosier that tried to add it does as it quits.
    forget_private_source(&c, &rosier_media::media::canonical_or_original(&around)).unwrap();
    assert!(bookmarks(&c).unwrap().contains_key(&book));
    assert_eq!(sources(&c).unwrap().iter().map(|s| s.id).collect::<Vec<_>>(), vec![src.id]);
    assert_eq!(ratings(&c).unwrap().get(&id), Some(&5));
}

/// One rosier quits after another made its private folder the library's.
#[test]
fn a_private_folder_made_the_librarys_elsewhere_stays() {
    let (d, c) = tmpdb();
    let folder = d.0.join("secret");
    std::fs::create_dir_all(&folder).unwrap();
    let stored = rosier_media::media::canonical_or_original(&folder);
    add_source_in(&c, &folder, true).unwrap();
    assert_eq!(private_elsewhere(&c, &[]).unwrap(), vec![stored.clone()]);
    assert!(private_elsewhere(&c, std::slice::from_ref(&stored)).unwrap().is_empty());
    add_source(&c, &folder).unwrap();
    assert!(private_elsewhere(&c, &[]).unwrap().is_empty());
    forget_private_source(&c, &stored).unwrap();
    assert_eq!(sources(&c).unwrap().len(), 1);
}

/// The view set for the folder itself goes too, and not that of a folder
/// whose name only starts the same.
#[test]
fn a_private_folder_leaves_no_view_of_its_own() {
    let (d, c) = tmpdb();
    let folder = d.0.join("secret");
    std::fs::create_dir_all(&folder).unwrap();
    add_source_in(&c, &folder, true).unwrap();
    let stored = rosier_media::media::canonical_or_original(&folder);
    let beside = stored.with_file_name("secrets");
    for p in [&stored, &stored.join("a.cbz"), &beside] {
        set_layout(&c, p, Some(1)).unwrap();
        set_crop(&c, p, true).unwrap();
    }
    forget_private_sources(&c).unwrap();
    assert_eq!(layouts(&c).unwrap().into_keys().collect::<Vec<_>>(), vec![beside.clone()]);
    assert_eq!(crops(&c).unwrap().into_keys().collect::<Vec<_>>(), vec![beside]);
}

/// Pages set alone, paired and skipped come back as they were, and with none left
/// the row goes.
#[test]
fn pages_set_alone_and_paired_are_kept() {
    let (_d, c) = tmpdb();
    let book = Path::new("/books/a.cbz");
    let (pages, paired, skipped) = ([1, 12].into(), [3].into(), [0, 40].into());
    let mut shift = BookShift { size: 7, mtime: 8, mtime_ns: 9, pages, paired, skipped };
    set_shift(&c, book, &shift).unwrap();
    assert_eq!(shifts(&c).unwrap()[book], shift);
    shift.pages.clear();
    set_shift(&c, book, &shift).unwrap();
    assert_eq!(shifts(&c).unwrap()[book], shift);
    shift.paired.clear();
    set_shift(&c, book, &shift).unwrap();
    assert_eq!(shifts(&c).unwrap()[book], shift);
    shift.skipped.clear();
    set_shift(&c, book, &shift).unwrap();
    assert!(shifts(&c).unwrap().is_empty());
}

/// Taken out of the library by hand, a private folder leaves nothing either.
/// One of the library's keeps the views for when it is added again.
#[test]
fn a_private_folder_taken_out_by_hand_leaves_nothing() {
    for private in [true, false] {
        let (d, c) = tmpdb();
        let folder = d.0.join("secret");
        std::fs::create_dir_all(&folder).unwrap();
        add_source_in(&c, &folder, private).unwrap();
        let src = sources(&c).unwrap().remove(0);
        set_crop(&c, &src.path.join("a.cbz"), true).unwrap();
        remove_source(&c, src.id).unwrap();
        assert_eq!(crops(&c).unwrap().is_empty(), private);
    }
}

/// Forgetting a private folder that fails halfway is tried again at the
/// next start, which finds the folder by its row.
#[test]
fn a_private_folder_half_forgotten_is_forgotten_at_the_next_start() {
    let (d, c) = tmpdb();
    let private = d.0.join("secret");
    std::fs::create_dir_all(&private).unwrap();
    add_source_in(&c, &private, true).unwrap();
    let book = rosier_media::media::canonical_or_original(&private).join("comic.cbz");
    set_bookmark(&c, &book, 3, true).unwrap();
    c.execute_batch("CREATE TRIGGER full BEFORE DELETE ON bookmark BEGIN SELECT RAISE(ABORT, 'disk full'); END;")
        .unwrap();
    assert!(forget_private_sources(&c).is_err());
    c.execute_batch("DROP TRIGGER full").unwrap();
    forget_private_sources(&c).unwrap();
    assert!(sources(&c).unwrap().is_empty() && bookmarks(&c).unwrap().is_empty());
}

/// An answer read from the file as it was is not kept for the file written
/// over it in the same second at the same size.
#[test]
fn an_answer_for_the_file_of_a_moment_ago_is_not_kept() {
    let (d, mut c) = tmpdb();
    let folder = d.0.join("media");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.jpg"), b"x").unwrap();
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    c.execute_batch("UPDATE item SET mtime_ns = 500").unwrap();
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
        c.query_row("EXPLAIN QUERY PLAN DELETE FROM playlist_item WHERE item_id = 1", [], |r| r.get(3)).unwrap();
    assert!(plan.contains("SEARCH"), "{plan}");
}

#[test]
fn an_older_database_gets_the_nanoseconds_column() {
    let d = TempDir::new("db");
    let path = d.0.join("old.db");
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
    assert_eq!(c.query_row("SELECT mtime_ns FROM item", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    drop(c);
    open(&path).expect("opens again once migrated");
}

#[test]
fn removing_a_source_tells_the_ids_that_went() {
    let dir = TempDir::new("removed-ids");
    for f in ["a/1.jpg", "a/2.jpg", "b/1.jpg"] {
        std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
        std::fs::write(dir.join(f), b"x").unwrap();
    }
    let mut c = open(&dir.join("t.db")).unwrap();
    for d in ["a", "b"] {
        add_source(&c, &dir.join(d)).unwrap();
    }
    let all = sources(&c).unwrap();
    for s in &all {
        sync_source(&mut c, s).unwrap();
    }
    let a = all.into_iter().find(|s| s.path.ends_with("a")).unwrap();
    // One gone from disk still has its row, and its id.
    std::fs::remove_file(dir.join("a/2.jpg")).unwrap();
    sync_source(&mut c, &a).unwrap();
    assert_eq!(remove_source(&c, a.id).unwrap().len(), 2);
    assert!(remove_source(&c, a.id).unwrap().is_empty());
}

#[test]
fn read_only_inspection_never_initializes_schema_or_favorites() {
    let (d, c) = tmpdb();
    let ro = open_read_only(&d.0.join("t.db")).unwrap();
    assert!(source_counts(&ro).unwrap().is_empty());
    assert!(counts(&ro).unwrap().iter().all(|(_, n)| *n == 0));
    assert_eq!(c.query_row("SELECT COUNT(*) FROM playlist", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    assert!(ro.execute("INSERT INTO source (path, added) VALUES (x'61', 0)", []).is_err());
    let empty = d.0.join("empty.db");
    Connection::open(&empty).unwrap();
    let ro = open_read_only(&empty).unwrap();
    assert!(counts(&ro).is_err());
    assert_eq!(ro.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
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
fn hidden_folders_drop_out_of_the_visible_items() {
    let (d, mut c) = tmpdb();
    let media = d.0.join("m");
    std::fs::create_dir_all(media.join("keep")).unwrap();
    std::fs::create_dir_all(media.join("hide/deep")).unwrap();
    for n in ["keep/1.jpg", "hide/2.jpg", "hide/deep/3.png", "top.mp4"] {
        std::fs::write(media.join(n), b"x").unwrap();
    }
    add_source(&c, &media).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    set_excluded(&c, &src.path.join("hide"), true).unwrap();
    let names: Vec<String> =
        visible_items(&c).unwrap().iter().map(|e| e.path.file_name().unwrap().to_string_lossy().into()).collect();
    assert_eq!(names, vec!["1.jpg", "top.mp4"]);
    // One file read alone agrees with the whole list.
    let keep = visible_item(&c, &src.path.join("keep/1.jpg")).unwrap().expect("a visible file");
    let listed = visible_items(&c).unwrap().into_iter().find(|e| e.path == keep.path).unwrap();
    assert_eq!((keep.id, keep.kind, keep.size, keep.mtime), (listed.id, listed.kind, listed.size, listed.mtime));
    assert!(visible_item(&c, &src.path.join("hide/2.jpg")).unwrap().is_none(), "hidden");
    assert!(visible_item(&c, &src.path.join("nope.jpg")).unwrap().is_none(), "not indexed");
}

#[test]
fn favorites_keep_order_and_toggle() {
    let (d, mut c) = tmpdb();
    let media = d.0.join("m");
    std::fs::create_dir_all(&media).unwrap();
    for n in ["1.jpg", "2.jpg", "3.jpg"] {
        std::fs::write(media.join(n), b"x").unwrap();
    }
    add_source(&c, &media).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
    set_favorite(&c, ids[2], true).unwrap();
    set_favorite(&c, ids[0], true).unwrap();
    set_favorite(&c, ids[0], true).unwrap(); // idempotent
    assert_eq!(favorites(&c).unwrap(), vec![ids[2], ids[0]]);
    set_favorite(&c, ids[2], false).unwrap();
    assert_eq!(favorites(&c).unwrap(), vec![ids[0]]);
    // Removing the source drops its playlist entries too.
    remove_source(&c, src.id).unwrap();
    assert!(favorites(&c).unwrap().is_empty());
}

#[test]
fn a_folder_inside_a_source_is_not_added_again() {
    let (d, c) = tmpdb();
    let inner = d.0.join("m/trip");
    std::fs::create_dir_all(&inner).unwrap();
    add_source(&c, &d.0.join("m")).unwrap();
    add_source(&c, &inner).unwrap();
    add_source(&c, &d.0.join("m")).unwrap();
    assert_eq!(sources(&c).unwrap().len(), 1);
}

#[test]
fn ratings_are_set_changed_and_taken_away() {
    let (d, mut c) = tmpdb();
    let media = d.0.join("m");
    std::fs::create_dir_all(&media).unwrap();
    for n in ["1.jpg", "2.jpg"] {
        std::fs::write(media.join(n), b"x").unwrap();
    }
    add_source(&c, &media).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
    set_rating(&c, ids[0], 3).unwrap();
    set_rating(&c, ids[1], 5).unwrap();
    set_rating(&c, ids[0], 4).unwrap();
    assert_eq!(ratings(&c).unwrap(), HashMap::from([(ids[0], 4), (ids[1], 5)]));
    set_rating(&c, ids[1], 0).unwrap();
    assert_eq!(ratings(&c).unwrap(), HashMap::from([(ids[0], 4)]));
    // Forgetting the folder forgets its ratings.
    remove_source(&c, src.id).unwrap();
    assert!(ratings(&c).unwrap().is_empty());
}

#[test]
fn watch_keeps_length_and_position_apart() {
    let (d, mut c) = tmpdb();
    let media = d.0.join("m");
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
    let folder = d.0.join("media");
    std::fs::create_dir_all(&folder).unwrap();
    for file in ["a.CR3", "b.raf", "c.nef", "d.orf"] {
        std::fs::write(folder.join(file), b"x").unwrap();
    }
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let undated = |c: &Connection| {
        for e in present_items(c).unwrap() {
            set_taken(c, e.id, if e.path.ends_with("d.orf") { 5 } else { 0 }).unwrap();
        }
    };
    let dated = |c: &Connection| {
        let taken = taken(c).unwrap();
        let items = present_items(c).unwrap().into_iter().filter(|e| taken.contains_key(&e.id));
        let mut names: Vec<_> = items.map(|e| e.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    undated(&c);
    c.execute_batch("PRAGMA user_version = 0").unwrap();
    let c = open(&d.0.join("t.db")).unwrap();
    assert_eq!(dated(&c), ["c.nef", "d.orf"]);
    undated(&c);
    assert_eq!(dated(&open(&d.0.join("t.db")).unwrap()).len(), 4, "once");
}

/// A tag has the files it was put on, follows its new name, and goes from a file with the
/// file. One onto the name of another leaves one tag with the files of both.
#[test]
fn tags_are_kept_with_their_files() {
    use crate::tags::Change;
    let (d, mut c) = tmpdb();
    let folder = d.0.join("media");
    std::fs::create_dir_all(&folder).unwrap();
    for file in ["a.png", "b.png", "c.png"] {
        std::fs::write(folder.join(file), file).unwrap();
    }
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let ids: Vec<i64> = present_items(&c).unwrap().iter().map(|e| e.id).collect();
    let put = |c: &Connection, id: i64, name: &str, on: bool| {
        change_tags(c, &Change::Put { id, name: name.into(), on }).unwrap();
    };
    let rename = |c: &Connection, from: &str, to: &str| {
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

/// When two searches have one name, the list on screen names them as the database does.
#[test]
fn a_change_of_the_searches_is_the_same_here_and_in_the_database() {
    use crate::saved::{Change, Search};
    let one = |name: &str, text: &str, used| Search {
        name: name.into(),
        text: text.into(),
        kind: crate::filters::KindFilter::All,
        orientation: crate::filters::Orientation::All,
        used,
    };
    let there = [one("night", "other", 1), one("night 2", "third", 2), one("day", "sun", 3)];
    let names = ["night", "night 2", "day", "new"];
    let searches_of = names.iter().flat_map(|n| ["other", "third", "sun", "local"].map(|t| one(n, t, 9)));
    let changes = searches_of.flat_map(|s| {
        let renamed = names.map(|to| Change::Rename { search: s.clone(), to: to.into() });
        [Change::New(s.clone()), Change::Used(s.clone(), 12), Change::Delete(s)].into_iter().chain(renamed)
    });
    for change in changes {
        let (_d, c) = tmpdb();
        there.iter().for_each(|s| change_searches(&c, &Change::New(s.clone())).unwrap());
        let mut here = there.to_vec();
        change_searches(&c, &change).unwrap();
        crate::saved::make(&mut here, &change);
        let sorted = |mut all: Vec<Search>| {
            all.sort_by(|a, b| a.name.cmp(&b.name));
            all
        };
        assert_eq!(sorted(here), sorted(searches(&c).unwrap()), "{change:?}");
    }
}

#[test]
fn searches_are_kept_by_their_names() {
    use crate::filters::{KindFilter, Orientation};
    use crate::saved::{Change, Search};
    let (_d, c) = tmpdb();
    let one = |name: &str, kind, orientation, used| Search {
        name: name.into(),
        text: "夜 -draft".into(),
        kind,
        orientation,
        used,
    };
    let mut all = vec![
        one("a", KindFilter::Books, Orientation::Square, 1),
        one("b", KindFilter::Videos, Orientation::Wide, 2),
        one("c", KindFilter::Photos, Orientation::Tall, 3),
        one("d", KindFilter::All, Orientation::All, 4),
    ];
    for s in &all {
        change_searches(&c, &Change::New(s.clone())).unwrap();
    }
    assert_eq!(searches(&c).unwrap(), all);
    change_searches(&c, &Change::Rename { search: all[0].clone(), to: "z".into() }).unwrap();
    change_searches(&c, &Change::Used(all[1].clone(), 9)).unwrap();
    change_searches(&c, &Change::Delete(all[2].clone())).unwrap();
    (all[0].name, all[1].used) = ("z".into(), 9);
    all.remove(2);
    let mut now = searches(&c).unwrap();
    now.sort_by(|a, b| (a.name == "z").cmp(&(b.name == "z")).reverse().then(a.name.cmp(&b.name)));
    assert_eq!(now, all);
    c.execute("UPDATE search SET kind = 77 WHERE name = 'z'", []).unwrap();
    assert_eq!(searches(&c).unwrap().len(), 2, "a kind of a newer rosier");
}

/// A tag made in private mode goes with it, unless a file of the library has it.
#[test]
fn tags_made_in_private_mode_leave_nothing() {
    use crate::tags::Change;
    let (d, mut c) = tmpdb();
    let folder = d.0.join("media");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.png"), "a").unwrap();
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let id = present_items(&c).unwrap()[0].id;
    for (name, private) in [("public", false), ("secret", true), ("used", true)] {
        change_tags(&c, &Change::New { name: name.into(), private }).unwrap();
    }
    change_tags(&c, &Change::Put { id, name: "used".into(), on: true }).unwrap();
    for _ in 0..2 {
        forget_private_sources(&c).unwrap();
        let mut left: Vec<String> = tags(&c).unwrap().into_keys().collect();
        left.sort();
        assert_eq!(left, ["public", "used"]);
        forget_private_tag(&c, "public").unwrap();
        // It is as any other from now on.
        change_tags(&c, &Change::Put { id, name: "used".into(), on: false }).unwrap();
    }
}

/// Two rosiers in private mode make the same tag and put it on files of their own
/// private folders. Whichever quits first, neither leaves the tag behind. On a file of
/// the library, the same tag stays.
#[test]
fn a_tag_two_private_rosiers_made_goes_with_both() {
    use crate::tags::Change;
    for on_the_library in [false, true] {
        let (d, mut c) = tmpdb();
        let other = open(&d.0.join("t.db")).unwrap();
        let (mut ids, mut stored) = (Vec::new(), Vec::new());
        for (name, private) in [("library", false), ("first", true), ("second", true)] {
            let folder = d.0.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("a.png"), "a").unwrap();
            add_source_in(&c, &folder, private).unwrap();
            // As stored: macOS and Windows give the temporary folder another spelling.
            let src = sources(&c).unwrap().into_iter().find(|s| s.path.ends_with(name)).unwrap();
            sync_source(&mut c, &src).unwrap();
            ids.push(present_items(&c).unwrap().into_iter().find(|i| i.path.starts_with(&src.path)).unwrap().id);
            stored.push(src.path);
        }
        for (conn, id) in [(&c, ids[1]), (&other, ids[2])] {
            change_tags(conn, &Change::New { name: "secret".into(), private: true }).unwrap();
            change_tags(conn, &Change::Put { id, name: "secret".into(), on: true }).unwrap();
        }
        if on_the_library {
            change_tags(&c, &Change::Put { id: ids[0], name: "secret".into(), on: true }).unwrap();
        }
        for (conn, folder) in [(&c, &stored[1]), (&other, &stored[2])] {
            forget_private_source(conn, folder).unwrap();
            forget_private_tag(conn, "secret").unwrap();
        }
        let left: Vec<String> = tags(&c).unwrap().into_keys().collect();
        let kept = if on_the_library { vec!["secret".to_string()] } else { Vec::new() };
        assert_eq!(left, kept, "on a file of the library: {on_the_library}");
        assert!(private_tags(&c).unwrap().is_empty());
    }
}

/// What was kept of the pictures before their settings were is read again, once.
#[test]
fn prompts_kept_without_the_settings_are_read_again() {
    let (d, mut c) = tmpdb();
    let folder = d.0.join("media");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.png"), b"x").unwrap();
    add_source(&c, &folder).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    let note = |c: &Connection| {
        assert!(set_prompt_if_unchanged(c, &present_items(c).unwrap()[0], "anowl").unwrap());
    };
    for version in 1..=3 {
        note(&c);
        c.execute_batch(&format!("PRAGMA user_version = {version}")).unwrap();
        c = open(&d.0.join("t.db")).unwrap();
        assert!(prompts(&c).unwrap().is_empty(), "from version {version}");
    }
    note(&c);
    assert_eq!(prompts(&open(&d.0.join("t.db")).unwrap()).unwrap().len(), 1, "once");
}

/// Only the last opened are kept, and an older time does not take a
/// place back.
#[test]
fn the_folders_opened_last_are_kept() {
    let (_d, c) = tmpdb();
    for i in 0..crate::recent::KEPT as i64 + 3 {
        set_recent(&c, Path::new(&format!("/{i}")), Some(i)).unwrap();
    }
    set_recent(&c, Path::new("/100"), Some(1000)).unwrap();
    set_recent(&c, Path::new("/100"), Some(5)).unwrap();
    set_recent(&c, Path::new("/202"), None).unwrap();
    let kept = recent(&c).unwrap();
    assert_eq!(kept.len(), crate::recent::KEPT - 1);
    assert_eq!(kept[..2], [("/100".into(), 1000), ("/201".into(), 201)]);
    assert_eq!(kept.last().unwrap().0, Path::new("/3"));
}

/// The number of a file that left the library goes to no other. A mark that waits to be saved to it
/// would go there.
#[test]
fn a_number_goes_to_no_other_file() {
    let dir = TempDir::new("numbers");
    for sub in ["a", "b"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        std::fs::write(dir.join(sub).join("1.jpg"), b"x").unwrap();
    }
    let mut conn = open(&dir.join("r.db")).unwrap();
    let add = |conn: &mut Connection, sub: &str| {
        add_source(conn, &dir.join(sub)).unwrap();
        let s = sources(conn).unwrap().pop().unwrap();
        sync_source(conn, &s).unwrap();
        present_items(conn).unwrap().remove(0)
    };
    let a = add(&mut conn, "a");
    assert!(version_of(&conn, a.id).unwrap().is_some_and(|v| v.same_as(a.version())));
    let source = sources(&conn).unwrap()[0].id;
    remove_source(&conn, source).unwrap();
    let b = add(&mut conn, "b");
    assert!(b.id > a.id);
    assert!(version_of(&conn, a.id).unwrap().is_none());
}

/// A place saved late does not take that of one reached later in another rosier. Seen to its end
/// here, the file is finished all the same.
#[test]
fn a_place_reached_later_stays() {
    let (_dir, c) = tmpdb();
    c.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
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
    c.execute_batch("PRAGMA user_version = 4; PRAGMA busy_timeout = 0").unwrap();
    let version = || c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
    let other = open(Path::new(c.path().unwrap())).unwrap();
    other.execute_batch("BEGIN; SELECT * FROM source").unwrap();
    clean(&c).unwrap();
    assert_eq!(version(), 4);
    other.execute_batch("COMMIT").unwrap();
    clean(&c).unwrap();
    assert_eq!(version(), CLEAN);
}

/// Two rosiers on one library do not take each other's tags and searches.
#[test]
fn what_two_rosiers_name_alike_stays_apart() {
    use crate::saved::Search;
    let dir = TempDir::new("alike");
    let c = open(&dir.join("r.db")).unwrap();
    let tag = |name: &str, private| crate::tags::Change::New { name: name.into(), private };
    change_tags(&c, &tag("owl", false)).unwrap();
    change_tags(&c, &tag("secret", true)).unwrap();
    assert_eq!(private_tags(&c).unwrap(), HashSet::from(["secret".to_string()]));
    // Made here too, it stays when the other one quits.
    change_tags(&c, &tag("secret", false)).unwrap();
    forget_private_tag(&c, "secret").unwrap();
    assert!(private_tags(&c).unwrap().is_empty() && tags(&c).unwrap().contains_key("secret"));

    let kept = |name: &str, text: &str| Search {
        name: name.into(),
        text: text.into(),
        kind: crate::filters::KindFilter::All,
        orientation: crate::filters::Orientation::All,
        used: 1,
    };
    let keep = |s: Search| change_searches(&c, &crate::saved::Change::New(s)).unwrap();
    keep(kept("Print", "model:owl"));
    keep(kept("Print", "model:bear"));
    // Tried again after a failure.
    keep(kept("Print", "model:owl"));
    let change = |change| change_searches(&c, &change).unwrap();
    change(crate::saved::Change::Rename { search: kept("Print 2", "model:bear"), to: "Print".into() });
    let mut all: Vec<_> = searches(&c).unwrap().into_iter().map(|s| (s.name, s.text)).collect();
    all.sort();
    assert_eq!(all, [("Print".into(), "model:owl".into()), ("Print 2".to_string(), "model:bear".to_string())]);
    // The rosier that kept the second one knows it as "Print".
    change(crate::saved::Change::Delete(kept("Print", "model:bear")));
    let left: Vec<_> = searches(&c).unwrap().into_iter().map(|s| s.text).collect();
    assert_eq!(left, ["model:owl"]);
}

/// A new file never gets the number of one that went. Another rosier that
/// has the library open would give it the stars and favorites of that one.
#[test]
fn a_number_is_given_to_one_file_only() {
    let dir = TempDir::new("numbers-once");
    for sub in ["a", "b", "c"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        std::fs::write(dir.join(sub).join("1.jpg"), b"x").unwrap();
    }
    let mut conn = open(&dir.join("r.db")).unwrap();
    for sub in ["a", "b"] {
        add_source(&conn, &dir.join(sub)).unwrap();
    }
    let all = sources(&conn).unwrap();
    all.iter().for_each(|s| drop(sync_source(&mut conn, s).unwrap()));
    let last = present_items(&conn).unwrap().iter().map(|e| e.id).max().unwrap();
    // Each way out and in: with its folder, over a deleted name, and one
    // file on its own.
    remove_source(&conn, all[1].id).unwrap();
    std::fs::write(dir.join("a/2.jpg"), b"x").unwrap();
    sync_source(&mut conn, &all[0]).unwrap();
    let second = present_items(&conn).unwrap().iter().map(|e| e.id).max().unwrap();
    assert!(second > last, "{second} after {last}");
    std::fs::remove_file(dir.join("a/2.jpg")).unwrap();
    sync_source(&mut conn, &all[0]).unwrap();
    std::fs::write(dir.join("a/2.jpg"), b"another").unwrap();
    assert!(add_file(&conn, &all[0].path.join("2.jpg")).unwrap());
    let third = present_items(&conn).unwrap().iter().map(|e| e.id).max().unwrap();
    assert!(third > second, "{third} after {second}");
}

/// The parts of a video watched in two rosiers add up to what either saw.
#[test]
fn the_parts_watched_elsewhere_stay() {
    let (_d, c) = tmpdb();
    c.execute_batch(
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
    c.execute_batch(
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
            c.execute_batch("PRAGMA secure_delete = OFF; PRAGMA user_version = 4;").unwrap();
        }
        let dir = d.0.join("zebra");
        std::fs::create_dir_all(&dir).unwrap();
        (0..40).for_each(|k| std::fs::write(dir.join(format!("zebra-{k}.png")), b"x").unwrap());
        add_source_in(&c, &dir, true).unwrap();
        let source = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &source).unwrap();
        assert_eq!(visible_items(&c).unwrap().len(), 40);
        set_bookmark(&c, &source.path.join("zebra-1.cbz"), 1, true).unwrap();
        forget_private_source(&c, &source.path).unwrap();
        let path = PathBuf::from(c.path().unwrap());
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
    let all = |c: &Connection| -> Vec<String> {
        let mut st =
            c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'").unwrap();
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
    let private = d.0.join("private");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("a.png"), "a").unwrap();
    add_source_in(&c, &private, true).unwrap();
    let src = sources(&c).unwrap().remove(0);
    sync_source(&mut c, &src).unwrap();
    assert_eq!(all(&c), said(true), "with a folder added in private mode");
}
