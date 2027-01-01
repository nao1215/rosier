use super::*;
use crate::page_shift::BookShift;
use rosier_media::test_dir::TempDir;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// A second client for setting up legacy fixtures and simulating external edits.
pub(crate) fn sql(store: &Store) -> Connection {
    let sql = Connection::open_with_flags(store.database_path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    sql.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    sql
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

pub(super) fn tmpdb() -> (TempDir, Store) {
    let d = TempDir::new("db");
    let c = initialize(&d.0.join("t.db")).unwrap();
    (d, c)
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
            assert!(sql(&c).prepare("SELECT private FROM source").is_err(), "{version}: not written to");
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
            sql(&c)
                .execute_batch(
                    "UPDATE source SET mounted = 1, private = 0; UPDATE item SET mtime_ns = 5;
                 UPDATE watch SET finished = 1",
                )
                .unwrap();
        }
    }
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

#[test]
fn removing_a_source_tells_the_ids_that_went() {
    let dir = TempDir::new("removed-ids");
    for f in ["a/1.jpg", "a/2.jpg", "b/1.jpg"] {
        std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
        std::fs::write(dir.join(f), b"x").unwrap();
    }
    let mut c = initialize(&dir.join("t.db")).unwrap();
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
    sql(&c).execute("UPDATE search SET kind = 77 WHERE name = 'z'", []).unwrap();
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
    let mut conn = initialize(&dir.join("r.db")).unwrap();
    let add = |conn: &mut Store, sub: &str| {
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

/// Two rosiers on one library do not take each other's tags and searches.
#[test]
fn what_two_rosiers_name_alike_stays_apart() {
    use crate::saved::Search;
    let dir = TempDir::new("alike");
    let c = initialize(&dir.join("r.db")).unwrap();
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
    let mut conn = initialize(&dir.join("r.db")).unwrap();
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
