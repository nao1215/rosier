use super::shown::{ListCounts, SORT_KEYS};
use super::*;
use crate::entries::{Entries, nr, nrs};

pub use rosier_media::test_dir::entry;

#[test]
fn a_file_looked_at_twice_keeps_its_id() {
    let first = visit_entries(vec![entry(0, "/v/twice.jpg", Kind::Image, 1, 1)]);
    let again =
        visit_entries(vec![entry(0, "/v/twice.jpg", Kind::Image, 1, 1), entry(0, "/v/new.jpg", Kind::Image, 1, 1)]);
    assert_eq!(first[0].id, again[0].id);
    assert!(again[1].id < 0 && again[1].id != again[0].id);
}

/// A tile's shape in the justified grid is what the file says, turned as
/// the user turned it, and a usual one until that is known.
#[test]
fn a_shape_comes_from_the_file_and_follows_the_turn() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/shapes") }];
    let items = vec![
        entry(1, "/shapes/1.jpg", Kind::Image, 1, 1),
        entry(2, "/shapes/2.mp4", Kind::Video, 1, 1),
        entry(3, "/shapes/3.cbz", Kind::Book, 1, 1),
        entry(4, "/shapes/4.jpg", Kind::Image, 1, 1),
    ];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    assert_eq!([lib.shape(nr(0)), lib.shape(nr(1)), lib.shape(nr(9))], [1.0, 16.0 / 9.0, 1.0]);
    assert!((0.70..0.71).contains(&lib.shape(nr(2))), "a book's page");
    assert_eq!(
        lib.unread(crate::library::Unread::Shape).iter().map(|e| e.id).collect::<Vec<_>>(),
        [1, 4],
        "pictures only"
    );
    // A header that gives no size leaves the usual one.
    for unread in [(0, 0), (0, 5), (5, 0)] {
        lib.learned.shapes.insert(1, unread);
        assert_eq!(lib.shape(nr(0)), 1.0);
    }
    assert_eq!(lib.unread(crate::library::Unread::Shape).iter().map(|e| e.id).collect::<Vec<_>>(), [4], "read already");
    // The thumbnail then says it, once.
    assert!(!lib.learn_shape(nr(0), (0, 200)) && !lib.learn_shape(nr(0), (300, 0)) && !lib.learn_shape(nr(9), (3, 2)));
    assert!(lib.learn_shape(nr(0), (300, 200)));
    assert_eq!(lib.shape(nr(0)), 1.5);
    assert!(!lib.learn_shape(nr(0), (100, 200)), "known already");
    assert_eq!(lib.shape(nr(0)), 1.5);
    assert!(!lib.learn_shape(nr(3), (300, 300)), "a square looks as it did");
    assert_eq!(lib.learned.shapes.get(&4), Some(&(300, 300)));
    // Turned by the user, the sides swap, and a thumbnail comes turned.
    rosier_media::turn::turn(Path::new("/shapes/1.jpg"), 1);
    assert!((lib.shape(nr(0)) - 200.0 / 300.0).abs() < 1e-6);
    lib.learned.shapes.remove(&1);
    assert!(lib.learn_shape(nr(0), (200, 300)));
    assert_eq!(lib.learned.shapes.get(&1), Some(&(300, 200)), "kept as the file has it");
    rosier_media::turn::forget(Path::new("/shapes/1.jpg"));
    lib.learned.shapes.insert(1, (300, 100));
    assert_eq!(lib.shape(nr(0)), 3.0);
}

/// Ten seconds from either end, or the last twentieth of a long video,
/// count as not started or watched.
#[test]
fn a_place_is_kept_only_away_from_both_ends() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let kept_at = |pos: f64, dur: f64| {
        let mut lib = Library::default();
        let items = vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1)];
        lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        lib.record(nr(0), 30.0, 0.0, false, 1);
        assert_eq!(lib.duration(nr(0)), None, "a length of 0 is not known yet");
        lib.record(nr(0), pos, dur, false, 2);
        lib.resume_at(nr(0))
    };
    assert_eq!(kept_at(9.9, 100.0), None);
    assert_eq!(kept_at(10.0, 100.0), Some(10.0));
    assert_eq!(kept_at(89.0, 100.0), Some(89.0));
    assert_eq!(kept_at(90.0, 100.0), None);
    assert_eq!(kept_at(949.0, 1000.0), Some(949.0));
    assert_eq!(kept_at(950.0, 1000.0), None);
}

/// Where playback went is counted in the stretch of the video it is in.
#[test]
fn watched_seconds_go_to_their_stretch() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let mut lib = Library::default();
    let items = vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1)];
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    let dur = 2.0 * HEAT_BINS as f64;
    for (pos, dur, secs) in [(1.0, 0.0, 1.0), (1.0, dur, 0.0), (-1.0, dur, 1.0), (dur, dur, 1.0)] {
        assert!(lib.add_watched(nr(0), pos, dur, secs).is_none());
    }
    assert_eq!(lib.add_watched(nr(0), 0.5, dur, 2.0).map(|(id, _)| id), Some(1));
    lib.add_watched(nr(0), 7.0, dur, 4.0);
    lib.add_watched(nr(0), 7.5, dur, 1.0);
    lib.add_watched(nr(0), dur - 0.1, dur, 3.0);
    let bins = &lib.watched.heat[&1];
    assert_eq!((bins[0], bins[3], bins[HEAT_BINS - 1]), (2.0, 5.0, 3.0));
    assert_eq!(bins.iter().sum::<f32>(), 10.0);
}

/// Folders looked at are held once each, read anew, merged and let go
/// one by one.
#[test]
fn folders_looked_at_are_held_once_and_let_go_alone() {
    let dir = |d: &str| PathBuf::from(format!("/looked/{d}"));
    let files = |paths: &[&str]| -> Vec<Entry> {
        paths.iter().map(|p| entry(-1, &format!("/looked/{p}"), Kind::Image, 1, 1)).collect()
    };
    let holds = |l: &Looked, dirs: &[&str], paths: &[&str]| {
        let mut held = l.dirs.clone();
        held.sort();
        assert_eq!(held, dirs.iter().map(|d| dir(d)).collect::<Vec<_>>());
        let shown: Vec<_> = l.entries().iter().map(|e| e.path.clone()).collect();
        assert_eq!(shown, paths.iter().map(|p| dir(p)).collect::<Vec<_>>());
    };
    let b = Looked::default().with(dir("b"), files(&["b/1.jpg", "b/2.jpg"]));
    let ab = b.with(dir("a"), files(&["a/1.jpg"]));
    holds(&ab, &["a", "b"], &["a/1.jpg", "b/1.jpg", "b/2.jpg"]);
    assert!(ab.has(&dir("b")) && !b.has(&dir("a")));
    assert!(ab.covers(&b) && !b.covers(&ab));
    // Read again after a file went and another came.
    let anew = ab.with(dir("b"), files(&["b/2.jpg", "b/3.jpg"]));
    holds(&anew, &["a", "b"], &["a/1.jpg", "b/2.jpg", "b/3.jpg"]);
    // The other's read of a folder both hold wins.
    let bc = Looked::default().with(dir("b"), files(&["b/9.jpg"])).with(dir("c"), files(&["c/1.jpg"]));
    holds(&ab.union(&bc), &["a", "b", "c"], &["a/1.jpg", "b/9.jpg", "c/1.jpg"]);
    holds(&ab.keep(&[dir("a"), dir("z")]), &["a"], &["a/1.jpg"]);
    holds(&ab.keep(&[dir("b"), dir("a")]), &["a", "b"], &["a/1.jpg", "b/1.jpg", "b/2.jpg"]);
    // The library took `b` in. Its scan left the hidden folder out, so
    // that one stays looked at.
    let ab = ab.with(dir("b/.kept"), files(&["b/.kept/1.jpg"]));
    let source = |p: PathBuf| vec![Source { id: 1, path: p }];
    holds(&ab.without_held(&source(dir("b")), &[]), &["a", "b/.kept"], &["a/1.jpg", "b/.kept/1.jpg"]);
    holds(
        &ab.without_held(&source(dir("z")), &[]),
        &["a", "b", "b/.kept"],
        &["a/1.jpg", "b/.kept/1.jpg", "b/1.jpg", "b/2.jpg"],
    );
}

/// A file let go with its folder gets a new id when it is opened again,
/// so what was noted for the old one is not taken for its own.
#[test]
fn a_file_let_go_gets_a_new_id() {
    let read = || visit_entries(vec![entry(0, "/let-go/1.jpg", Kind::Image, 1, 1)]);
    let first = read();
    let looked = Looked::default().with(PathBuf::from("/let-go"), first.clone());
    assert_eq!(read()[0].id, first[0].id, "while it is held");
    looked.keep(&[]);
    assert_ne!(read()[0].id, first[0].id);
}

/// The database knows nothing of files only looked at, so a read of it
/// leaves what was noted for them. What it says of the library's own
/// files takes the place of what was there.
#[test]
fn a_reload_keeps_what_was_noted_for_files_looked_at() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let items = vec![entry(1, "/a/1.jpg", Kind::Image, 1, 1)];
    let mut lib = Library::default();
    for id in [1, -5] {
        lib.marks.ratings.insert(id, 4);
        lib.marks.favorites.push(id);
        lib.marks.favorite_set.insert(id);
        lib.marks.hidden.insert(id);
        lib.learned.taken.insert(id, 9);
        lib.watched.places.insert(id, Watch { duration: Some(60.0), ..Default::default() });
        lib.watched.heat.insert(id, vec![1.0]);
    }
    let (inside, outside) = (PathBuf::from("/a/in.cbz"), PathBuf::from("/out/side.cbz"));
    for p in [&inside, &outside] {
        lib.kept.bookmarks.extend([(p.clone(), [3].into())]);
        lib.kept.shifts.extend([(p.clone(), Default::default())]);
        lib.kept.layouts.extend([(p.clone(), rosier_media::book::Layout::from_bits(1))]);
    }
    lib.apply(snapshot(&sources, items));
    fn only<K: Clone + Ord, V>(m: &HashMap<K, V>) -> Vec<K> {
        m.keys().cloned().collect()
    }
    assert_eq!(
        [only(&lib.marks.ratings), only(&lib.learned.taken), only(&lib.watched.places), only(&lib.watched.heat)],
        [[-5]; 4]
    );
    assert_eq!(lib.marks.hidden, HashSet::from([-5]));
    assert_eq!(lib.marks.favorites, [-5]);
    assert_eq!(
        [only(&lib.kept.bookmarks), only(&lib.kept.shifts), only(&lib.kept.layouts)],
        [(); 3].map(|()| [outside.clone()])
    );
}

#[test]
fn a_reload_keeps_the_shapes_learned_from_thumbnails() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let items = vec![entry(1, "/a/1.webp", Kind::Image, 1, 1)];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items.clone()), vec![], vec![]);
    lib.learned.shapes.insert(1, (300, 200));
    let snapshot = Snapshot { ratings: HashMap::from([(2, 3)]), ..snapshot(&sources, items) };
    lib.apply(snapshot);
    assert_eq!(lib.learned.shapes.get(&1), Some(&(300, 200)));
}

/// A database read of `items` with nothing marked.
fn snapshot(sources: &[Source], items: Vec<Entry>) -> Snapshot {
    Snapshot {
        library_id: None,
        versions: HashMap::new(),
        tags: HashMap::new(),
        private_tags: HashSet::new(),
        searches: Vec::new(),
        sources: sources.to_vec(),
        index: Index::build(sources, items),
        favorites: vec![],
        excluded: vec![],
        hidden: HashSet::new(),
        watch: HashMap::new(),
        heat: HashMap::new(),
        loops: HashMap::new(),
        ratings: HashMap::new(),
        taken: HashMap::new(),
        shapes: HashMap::new(),
        layouts: HashMap::new(),
        crops: HashMap::new(),
        recent: Vec::new(),
        shifts: HashMap::new(),
        bookmarks: HashMap::new(),
        turns: HashMap::new(),
    }
}

/// Of what a scan found edited, replaced and renamed, each loses what was
/// the old file's and keeps what is the user's. The others keep all.
#[test]
fn a_scans_changes_reach_what_is_kept_in_memory() {
    let mut lib = Library::default();
    for id in 1..=3 {
        lib.marks.ratings.insert(id, 4);
        lib.marks.favorites.push(id);
        lib.marks.favorite_set.insert(id);
        lib.marks.hidden.insert(id);
        lib.learned.taken.insert(id, 9);
        lib.learned.shapes.insert(id, (2, 1));
        lib.watched.places.insert(id, Watch { duration: Some(60.0), position: 30.0, at: 1, ..Default::default() });
        lib.watched.heat.insert(id, vec![1.0]);
    }
    let path = |n: &str| PathBuf::from(format!("/scan-changes/{n}"));
    for n in ["gone.cbz", "old.cbz", "same.cbz"] {
        lib.kept.bookmarks.extend([(path(n), Default::default())]);
        lib.kept.layouts.extend([(path(n), rosier_media::book::Layout::from_bits(1))]);
        rosier_media::turn::turn(&path(n), 1);
    }
    lib.apply_sync(&crate::db::SyncStats {
        changed_ids: vec![1],
        replaced_ids: vec![2],
        replaced: vec![path("gone.cbz")],
        renamed: vec![(path("old.cbz"), path("Old.cbz"))],
        ..Default::default()
    });
    let kept = |id: i64| {
        (
            [lib.marks.ratings.contains_key(&id), lib.marks.favorite_set.contains(&id), lib.marks.hidden.contains(&id)],
            [
                lib.learned.taken.contains_key(&id),
                lib.learned.shapes.contains_key(&id),
                lib.watched.places.contains_key(&id),
                lib.watched.heat.contains_key(&id),
            ],
        )
    };
    assert_eq!(kept(1), ([true; 3], [false; 4]), "edited");
    assert_eq!(kept(2), ([false; 3], [false; 4]), "replaced");
    assert_eq!(kept(3), ([true; 3], [true; 4]), "untouched");
    assert_eq!(lib.marks.favorites, vec![1, 3]);
    let of = |n: &str| {
        (
            lib.kept.bookmarks.contains_key(&path(n)),
            lib.kept.layouts.contains_key(&path(n)),
            rosier_media::turn::of(&path(n)),
        )
    };
    assert!(!of("gone.cbz").0 && of("gone.cbz").2 == 0, "replaced");
    assert_eq!(of("old.cbz"), (false, false, 0));
    assert_eq!(of("Old.cbz"), (true, true, 1), "renamed");
    assert_eq!(of("same.cbz"), (true, true, 1));
    for n in ["Old.cbz", "same.cbz"] {
        rosier_media::turn::forget(&path(n));
    }
    // One moved to where another was, deleted before, has nothing of that.
    lib.kept.bookmarks.extend([(path("there.cbz"), Default::default())]);
    lib.kept.layouts.extend([(path("there.cbz"), rosier_media::book::Layout::from_bits(1))]);
    rosier_media::turn::turn(&path("there.cbz"), 1);
    rosier_media::turn::turn(&path("moves.cbz"), 2);
    lib.apply_sync(&crate::db::SyncStats {
        moved_onto: vec![path("there.cbz")],
        renamed: vec![(path("moves.cbz"), path("there.cbz"))],
        ..Default::default()
    });
    assert!(!lib.kept.bookmarks.contains_key(&path("there.cbz")) && !lib.kept.layouts.contains_key(&path("there.cbz")));
    assert_eq!(rosier_media::turn::of(&path("there.cbz")), 2, "its own");
    rosier_media::turn::forget(&path("there.cbz"));
    // Another file came under a deleted one's name in another case. It is renamed and
    // then replaced, and has nothing of the deleted one.
    lib.kept.bookmarks.extend([(path("Case.cbz"), Default::default())]);
    lib.apply_sync(&crate::db::SyncStats {
        replaced: vec![path("CASE.cbz")],
        renamed: vec![(path("Case.cbz"), path("CASE.cbz"))],
        ..Default::default()
    });
    assert!(!lib.kept.bookmarks.contains_key(&path("CASE.cbz")));
}

/// A favorite given stars keeps its place among the favorites when the
/// library is read again, and new ones go last in the order added.
#[test]
fn stars_do_not_move_a_favorite() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let items: Vec<Entry> = (1..=5).map(|n| entry(n, &format!("/a/{n}.jpg"), Kind::Image, 1, 1)).collect();
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items.clone()), vec![1, 2, 3], vec![]);
    let given = [(4, true), (3, true), (1, false)].map(|(at, on)| lib.set_favorite(nr(at), on).unwrap());
    // One from outside the library, which the database does not have.
    lib.marks.favorites.push(-1);
    take(&mut lib, Snapshot { favorites: vec![1, 2, 3], ..snapshot(&sources, items) }, &given);
    assert_eq!(lib.marks.favorites, vec![1, 3, 5, 4, -1]);
}

/// A renamed file kept its id, and is the same file. Another file under the id is
/// not.
#[test]
fn a_renamed_file_is_followed() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let old = Entries::new(vec![entry(1, "/a/Photo.jpg", Kind::Image, 1, 1), entry(2, "/a/z.jpg", Kind::Image, 1, 2)]);
    let mut lib = Library::default();
    let now = vec![entry(2, "/a/0.jpg", Kind::Image, 1, 1), entry(1, "/a/PHOTO.jpg", Kind::Image, 1, 1)];
    lib.replace(sources.clone(), Index::build(&sources, now), vec![], vec![]);
    assert_eq!(lib.moved(&old, nr(0)), Some(nr(1)));
    assert_eq!(lib.moved(&old, nr(1)), None);
    assert_eq!((lib.same_file(&old[nr(0)]), lib.same_file(&old[nr(1)])), (Some(nr(1)), None));
    // What is known of a comic in volumes has their names in it.
    let of = |path: &str, ns: u32| Entry { mtime_ns: ns, ..entry(3, path, Kind::Book, 9, 9) };
    lib.replace(sources.clone(), Index::build(&sources, vec![of("/a/new/c.part1.rar", 7)]), vec![], vec![]);
    assert_eq!(lib.moved(&Entries::new(vec![of("/a/old/c.part1.rar", 5)]), nr(0)), Some(nr(0)));
}

/// Sorting reads each file's date once, and only of what the search
/// matches.
#[test]
fn sorting_reads_each_date_once() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let items: Vec<Entry> =
        (0..1000).map(|n| entry(n + 1, &format!("/a/{n:04}.jpg"), Kind::Image, 1, (n * 7 % 1000) as u64)).collect();
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    let count = |text: &str| {
        SORT_KEYS.set(0);
        let query = crate::query::Query::new(text, false);
        let v = lib.list(&ListOf {
            scope: Scope::All,
            subfolders: Subfolders::Included,
            kind: KindFilter::All,
            orientation: Orientation::All,
            sort: SortBy::Taken,
            dir: None,
            query,
        });
        assert!(v.is_sorted_by_key(|&i| std::cmp::Reverse(lib.entries[i].mtime)));
        (v.len(), SORT_KEYS.get())
    };
    assert_eq!(count(""), (1000, 1000));
    assert_eq!(count("099"), (11, 11), "0099 and 0990 to 0999");
}

/// Takes what was `read` before the marks `given`.
fn take(lib: &mut Library, mut read: Snapshot, given: &[Marked]) {
    given.iter().for_each(|marked| read.give(marked));
    lib.apply(read);
}

/// A place noted while the library was being read, and the mark of a finished book taken off or
/// put on meanwhile, stay when the read arrives.
#[test]
fn places_noted_while_the_library_was_read_stay_when_it_arrives() {
    let sources = vec![Source { id: 1, path: "/b".into() }];
    let items = || (1..=3).map(|k| entry(k, &format!("/b/vol{k}.cbz"), Kind::Book, 60, k as u64)).collect::<Vec<_>>();
    let mut lib = Library::default();
    let done = Watch { duration: Some(20.0), position: 0.0, at: 1, finished: true };
    lib.apply(Snapshot { watch: HashMap::from([(1, done)]), ..snapshot(&sources, items()) });
    // Read before the changes below, with the third book's pages counted.
    let counted = Watch { duration: Some(8.0), ..Default::default() };
    let read = Snapshot { watch: HashMap::from([(1, done), (3, counted)]), ..snapshot(&sources, items()) };
    let off = lib.unfinish(nr(0)).unwrap().0;
    let place = lib.record_page(nr(1), 19, 20, true, true, 2).unwrap();
    let given = [off, place.into()];
    take(&mut lib, read, &given);
    assert!(!lib.is_finished(nr(0)), "the mark taken off");
    assert!(lib.is_finished(nr(1)), "the mark put on");
    assert_eq!(lib.duration(nr(1)), Some(20.0), "the pages counted here");
    assert_eq!(lib.duration(nr(2)), Some(8.0), "what only the read knew");
}

/// A finished book whose mark was taken off elsewhere is finished again when its end is reached
/// again.
#[test]
fn an_end_reached_again_is_saved_again() {
    let sources = vec![Source { id: 1, path: "/b".into() }];
    let read = || snapshot(&sources, vec![entry(1, "/b/vol1.cbz", Kind::Book, 60, 1)]);
    let mut lib = Library::default();
    lib.apply(read());
    let _ = lib.record_page(nr(0), 19, 20, true, true, 2).unwrap();
    lib.apply(read());
    assert!(!lib.is_finished(nr(0)));
    assert!(lib.record_page(nr(0), 19, 20, true, true, 3).is_some_and(|place| place.watch().finished));
}

/// Stars, a favorite and a file hidden while the library was being read
/// stay when the read arrives. It was taken from the database before them,
/// and they went back off on screen until rosier started again.
#[test]
fn marks_made_while_the_library_was_read_stay_when_it_arrives() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let items = vec![entry(1, "/a/1.jpg", Kind::Image, 1, 1), entry(2, "/a/2.jpg", Kind::Image, 1, 1)];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items.clone()), vec![], vec![]);
    lib.marks.ratings.insert(2, 3);
    // Read from the database now; the marks below come after.
    let snapshot = Snapshot {
        library_id: None,
        versions: HashMap::new(),
        tags: HashMap::new(),
        private_tags: HashSet::new(),
        searches: Vec::new(),
        sources: sources.clone(),
        index: Index::build(&sources, items),
        favorites: vec![],
        excluded: vec![],
        hidden: HashSet::new(),
        watch: HashMap::new(),
        heat: HashMap::new(),
        loops: HashMap::new(),
        ratings: HashMap::from([(2, 3)]),
        taken: HashMap::new(),
        shapes: HashMap::new(),
        layouts: HashMap::new(),
        crops: HashMap::new(),
        recent: Vec::new(),
        shifts: HashMap::new(),
        bookmarks: HashMap::new(),
        turns: HashMap::new(),
    };
    let given = [
        lib.set_rating(nr(0), 5),
        lib.set_favorite(nr(0), true),
        lib.toggle_hidden(nr(0)),
        lib.set_rating(nr(1), 0),
        lib.set_favorite(nr(1), true),
        lib.set_favorite(nr(0), false),
        lib.set_favorite(nr(0), true),
    ];
    take(&mut lib, snapshot, &given.map(Option::unwrap));
    assert_eq!(lib.marks.ratings.get(&1), Some(&5));
    assert_eq!(
        (&lib.marks.favorites[..], lib.marks.hidden.contains(&1)),
        (&[2, 1][..], true),
        "the last one added is last"
    );
    assert_eq!(lib.marks.ratings.get(&2), None, "the stars taken away stay away");
}

/// So does what is kept by path, and tags and searches. A mark of a file renamed since goes to its
/// new name, and one of a file that is gone goes nowhere.
#[test]
fn what_is_kept_by_path_and_set_while_the_library_was_read_stays() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/by-path-read") }];
    let book = |name: &str| entry(1, &format!("/by-path-read/{name}.cbz"), Kind::Book, 1, 1);
    let mut lib = Library::default();
    lib.apply(snapshot(&sources, vec![book("a")]));
    let shift = BookShift { pages: [3].into(), ..BookShift::of(&book("a")) };
    let tag = crate::tags::Change::Put { id: 1, name: "owl".into(), on: true };
    let given = [
        lib.bookmark(nr(0), vec![(3, true)]),
        lib.set_crop(nr(0), true),
        lib.set_shift(nr(0), shift),
        lib.set_layout(nr(0), Some(rosier_media::book::Layout::from_bits(1))),
        lib.turn(nr(0), 1),
        lib.change_tags(tag),
    ]
    .map(Option::unwrap);
    let kept = |lib: &Library, name: &str| {
        let path = book(name).path;
        let has = [
            lib.kept.bookmarks.contains_key(&path),
            lib.kept.crops.contains_key(&path),
            lib.kept.shifts.contains_key(&path),
            lib.kept.layouts.contains_key(&path),
            lib.marks.tags.is_on(1, "owl"),
        ];
        (has, rosier_media::turn::of(&path))
    };
    take(&mut lib, snapshot(&sources, vec![book("a")]), &given);
    assert_eq!(kept(&lib, "a"), ([true; 5], 1));
    take(&mut lib, snapshot(&sources, vec![book("b")]), &given);
    assert_eq!((kept(&lib, "b"), kept(&lib, "a").0[..4].to_vec()), (([true; 5], 1), vec![false; 4]));
    // The database has none of them at the next read.
    lib.apply(snapshot(&sources, vec![book("b")]));
    assert_eq!(kept(&lib, "b").0, [false; 5]);
    let another = vec![Entry { id: 2, ..book("b") }];
    take(&mut lib, snapshot(&sources, another), &given);
    assert_eq!(kept(&lib, "b").0, [false; 5], "it is another file");
    ["a", "b"].iter().for_each(|name| rosier_media::turn::forget(&book(name).path));
}

/// A page set alone in a book that was written over does not replace what is kept for the new one.
#[test]
fn pages_set_in_a_book_written_over_do_not_hide_those_of_the_new_one() {
    let sources = vec![Source { id: 1, path: "/shifts".into() }];
    let book = |size| entry(1, "/shifts/a.cbz", Kind::Book, size, 1);
    let mut lib = Library::default();
    lib.apply(snapshot(&sources, vec![book(1)]));
    let set = |book: &Entry, page| BookShift { pages: [page].into(), ..BookShift::of(book) };
    let given = lib.set_shift(nr(0), set(&book(1), 3)).unwrap();
    let mut read = snapshot(&sources, vec![book(2)]);
    read.shifts.insert(book(2).path, set(&book(2), 7));
    take(&mut lib, read, &[given]);
    assert_eq!(lib.shift_of(nr(0)), Some(&set(&book(2), 7)));
}

/// The sidebar does not count a file only looked at, also when it is hidden and shown again.
#[test]
fn hiding_a_file_only_looked_at_leaves_the_counts() {
    let sources = vec![Source { id: 1, path: "/counts".into() }];
    let files = || vec![entry(-1, "/counts/.tmp.mp4", Kind::Video, 1, 1), entry(2, "/counts/a.mp4", Kind::Video, 1, 1)];
    let mut lib = Library::default();
    lib.apply(snapshot(&sources, files()));
    let counts = |lib: &Library| (lib.source_counts[0].videos, lib.list_counts(KindFilter::Videos).unfinished);
    assert_eq!(counts(&lib), (1, 1));
    let _ = lib.toggle_hidden(nr(0));
    assert_eq!(counts(&lib), (1, 1));
    lib.set_index(Index::build(&sources, files()));
    let _ = lib.toggle_hidden(nr(0));
    assert_eq!(counts(&lib), (1, 1));
}

/// What is set for a file only looked at, as in a hidden folder, stays while the library is read.
#[test]
fn what_is_set_for_a_file_only_looked_at_stays() {
    let sources = vec![Source { id: 1, path: "/looked".into() }];
    let looked = Entry { id: -1, ..entry(0, "/looked/.thumbs/a.cbz", Kind::Book, 1, 1) };
    let mut lib = Library::default();
    lib.apply(snapshot(&sources, vec![looked.clone()]));
    let marked = lib.set_layout(nr(0), Some(rosier_media::book::Layout::from_bits(1))).unwrap();
    assert!(!marked.lasts());
    take(&mut lib, snapshot(&sources, vec![looked.clone()]), &[]);
    assert!(lib.kept.layouts.contains_key(&looked.path));
}

#[test]
fn a_folder_looked_at_goes_in_path_order_and_stays_out_of_the_library_lists() {
    let items = vec![entry(1, "/a/1.jpg", Kind::Image, 1, 1), entry(2, "/c/1.jpg", Kind::Image, 1, 1)];
    let visit = visit_entries(vec![
        entry(0, "/b/1.jpg", Kind::Image, 1, 1),
        entry(0, "/b/10.jpg", Kind::Image, 1, 1),
        entry(0, "/b/2.jpg", Kind::Image, 1, 1),
    ]);
    let visit: Vec<Entry> = {
        let mut v = visit;
        v.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        v
    };
    let merged = with_visit(items.clone(), &visit);
    let paths: Vec<&str> = merged.iter().map(|e| e.path.to_str().unwrap()).collect();
    assert_eq!(paths, ["/a/1.jpg", "/b/1.jpg", "/b/2.jpg", "/b/10.jpg", "/c/1.jpg"]);
    assert!(visit.iter().all(|e| !kept(e.id)));
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }, Source { id: 2, path: PathBuf::from("/c") }];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, merged), vec![], vec![]);
    let all = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
    assert_eq!(all.len(), 2, "the library lists its own files only");
    let folder = lib.shown(&Scope::Folder("/b".into()), Subfolders::Included, KindFilter::All, SortBy::Name, None);
    assert_eq!(folder.len(), 3, "the folder looked at goes through its files");
    let b = lib.find(Path::new("/b/2.jpg")).unwrap();
    let _ = lib.set_rating(b, 5);
    assert!(lib.shown(&Scope::Rated, Subfolders::Included, KindFilter::All, SortBy::Name, None).is_empty());
    // The same file in the library and in the folder looked at (a folder
    // added after it was opened) is the library's.
    let mut items = items;
    items.insert(1, entry(3, "/b/2.jpg", Kind::Image, 1, 1));
    let merged = with_visit(items, &visit);
    assert_eq!(merged.len(), 5);
    assert_eq!(merged.iter().find(|e| e.path == Path::new("/b/2.jpg")).map(|e| e.id), Some(3));
}

#[test]
fn a_source_issue_comes_from_the_folder_and_the_scan() {
    let dir = rosier_media::test_dir::TempDir::new("issue");
    assert_eq!(SourceIssue::of(&dir, 0), None);
    assert_eq!(SourceIssue::of(&dir, 3), Some(SourceIssue::Unreadable(3)));
    assert_eq!(SourceIssue::of(&dir.join("gone"), 0), Some(SourceIssue::Missing));
    let file = dir.join("a.jpg");
    std::fs::write(&file, b"x").unwrap();
    assert_eq!(SourceIssue::of(&file, 0), Some(SourceIssue::Missing), "a file where the folder was");
}

/// Photos in `/`, each with when it was taken (0 is not known).
pub(crate) fn photos(files: &[(&str, i64)]) -> Library {
    let mut items: Vec<Entry> =
        files.iter().enumerate().map(|(k, (path, _))| entry(k as i64 + 1, path, Kind::Image, 10, 1)).collect();
    items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
    let sources = vec![Source { id: 1, path: "/".into() }];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), Vec::new(), Vec::new());
    lib.learned.taken = files.iter().enumerate().map(|(k, &(_, at))| (k as i64 + 1, at)).collect();
    lib
}

fn sample() -> Library {
    let mut items = vec![
        entry(1, "/p/a.jpg", Kind::Image, 10, 3),
        entry(2, "/p/trip/b.jpg", Kind::Image, 30, 1),
        entry(3, "/p/trip/c.mp4", Kind::Video, 20, 2),
        entry(4, "/p/trip/day2/d.jpg", Kind::Image, 5, 5),
        entry(5, "/v/clip.mkv", Kind::Video, 50, 4),
    ];
    items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
    let sources = vec![Source { id: 1, path: "/p".into() }, Source { id: 2, path: "/v".into() }];
    let index = Index::build(&sources, items);
    let mut lib = Library::default();
    lib.replace(sources, index, vec![5, 2], Vec::new());
    lib
}

/// Files of the same date under a folder and its subfolders keep one order,
/// the library's. They came in the order of a map of folders, another on
/// each rescan, and the sort by date kept it.
#[test]
fn ties_under_subfolders_keep_the_library_order() {
    let mut items: Vec<Entry> = (0..8).map(|k| entry(k + 1, &format!("/p/f{k}/x.jpg"), Kind::Image, 10, 7)).collect();
    items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
    let sources = vec![Source { id: 1, path: "/p".into() }];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), Vec::new(), Vec::new());
    let shown = lib.shown(&Scope::Folder("/p".into()), Subfolders::Included, KindFilter::All, SortBy::Date, None);
    assert_eq!(shown, (0..8).collect::<Vec<_>>());
}

fn ids(lib: &Library, v: &[EntryIx]) -> Vec<i64> {
    v.iter().map(|&i| lib.entries[i].id).collect()
}

#[test]
fn videos_resume_where_they_stopped_unless_at_either_end() {
    let mut lib = sample();
    let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
    let c = lib.find(Path::new("/p/trip/c.mp4")).unwrap();
    assert!(lib.record(clip, 3.0, 600.0, false, 1).is_none(), "the first seconds are not kept");
    assert_eq!(lib.resume_at(clip), None);
    assert_eq!(lib.duration(clip), Some(600.0), "the length is kept anyway");
    let (id, w) = lib.record(clip, 120.0, 600.0, false, 2).unwrap().parts();
    assert_eq!((id, w.position, w.at), (5, 120.0, 2));
    assert_eq!(lib.resume_at(clip), Some(120.0));
    assert_eq!(lib.progress(clip), Some(0.2));
    lib.record(c, 50.0, 100.0, false, 3);
    assert_eq!(
        ids(&lib, &lib.shown(&Scope::Continue, Subfolders::Included, KindFilter::All, SortBy::Name, None)),
        vec![3, 5]
    );
    // Watched to the end: starts over, and leaves the list.
    let (_, w) = lib.record(clip, 595.0, 600.0, false, 4).unwrap().parts();
    assert_eq!(w.position, 0.0);
    assert_eq!(lib.resume_at(clip), None);
    assert_eq!(ids(&lib, &lib.continue_entries()), vec![3]);
    assert!(lib.record(clip, 0.5, 600.0, false, 5).is_none(), "nothing new to save");
}

#[test]
fn books_open_where_reading_stopped_unless_at_either_end() {
    let sources = vec![Source { id: 1, path: "/b".into() }];
    let items = vec![entry(6, "/b/vol1.cbz", Kind::Book, 60, 6), entry(7, "/b/vol2.cbz", Kind::Book, 60, 7)];
    let index = Index::build(&sources, items);
    let mut lib = Library::default();
    lib.replace(sources, index, Vec::new(), Vec::new());
    let book = lib.find(Path::new("/b/vol1.cbz")).unwrap();
    assert!(lib.record_page(book, 0, 20, false, false, 1).is_none(), "the cover is not kept");
    assert_eq!(lib.resume_page(book), None);
    let (id, w) = lib.record_page(book, 7, 20, false, false, 2).unwrap().parts();
    assert_eq!((id, w.position, w.duration, w.at), (6, 7.0, Some(20.0), 2));
    assert_eq!(lib.resume_page(book), Some(7));
    assert_eq!(lib.progress(book), Some(0.35), "the tile's bar runs as far as the page");
    assert!(lib.record_page(book, 7, 20, false, false, 3).is_none(), "the same page again: nothing new to save");
    assert_eq!(ids(&lib, &lib.continue_entries()), vec![6], "a book read part way is listed to go on with");
    // The last view (a spread starting at 19, or 18 and 19): read to the end.
    let (_, w) = lib.record_page(book, 19, 20, true, true, 4).unwrap().parts();
    assert_eq!(w.position, 0.0);
    assert_eq!(lib.resume_page(book), None);
    assert!(lib.continue_entries().is_empty());
    assert!(lib.record_page(book, 3, 0, true, false, 5).is_none(), "a book with no pages is not kept");
}

/// The list of unfinished files holds the videos and books not marked
/// finished, opened or not, and the photos never.
#[test]
fn a_video_watched_to_its_end_leaves_the_unfinished() {
    let mut lib = sample();
    let list =
        |lib: &Library, kind| ids(lib, &lib.shown(&Scope::Unfinished, Subfolders::Included, kind, SortBy::Name, None));
    assert_eq!(list(&lib, KindFilter::All), vec![3, 5], "never opened");
    assert!(list(&lib, KindFilter::Photos).is_empty() && list(&lib, KindFilter::Books).is_empty());
    let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
    let _ = lib.record(clip, 300.0, 600.0, false, 1).unwrap();
    assert_eq!(list(&lib, KindFilter::Videos), vec![3, 5], "part way");
    let (_, w) = lib.record(clip, 580.0, 600.0, true, 2).unwrap().parts();
    assert!(w.finished && lib.is_finished(clip));
    assert_eq!(list(&lib, KindFilter::All), vec![3]);
    assert!(lib.record(clip, 590.0, 600.0, true, 3).is_none(), "nothing new to save");
    // Watched again, it stays finished, and is one to continue too.
    let (_, w) = lib.record(clip, 100.0, 600.0, false, 4).unwrap().parts();
    assert!(lib.is_finished(clip) && !w.finished, "not finished now");
    assert_eq!((list(&lib, KindFilter::All), ids(&lib, &lib.continue_entries())), (vec![3], vec![5]));
    // Hidden, a finished file is not taken off the count twice.
    let _ = lib.toggle_hidden(clip);
    assert_eq!(lib.list_counts(KindFilter::All).unfinished, 1);
    let _ = lib.toggle_hidden(clip);
    assert_eq!(lib.list_counts(KindFilter::All).unfinished, 1);
    let _ = lib.unfinish(clip).unwrap();
    assert_eq!(list(&lib, KindFilter::All), vec![3, 5]);
    // Finished from its start on, as a clip shorter than the margin is.
    assert!(lib.record(nr(3), 2.0, 2.0, true, 5).is_some());
    assert!(!at_video_end(0.5, 8.0) && at_video_end(7.7, 8.0) && at_video_end(6900.0, 7200.0));
    assert!(!at_video_end(5.0, 0.0), "of unknown length");
}

/// A book read to its end is marked, and stays marked while it is read
/// again, until the mark is taken off.
#[test]
fn a_book_read_to_its_end_is_marked_until_the_mark_is_taken_off() {
    let sources = vec![Source { id: 1, path: "/b".into() }];
    let items = vec![entry(6, "/b/vol1.cbz", Kind::Book, 60, 6), entry(7, "/b/vol2.cbz", Kind::Book, 60, 7)];
    let index = Index::build(&sources, items);
    let mut lib = Library::default();
    lib.replace(sources, index, Vec::new(), Vec::new());
    let (one, two) = (0, 1);
    let _ = lib.record_page(nr(one), 7, 20, false, false, 1).unwrap();
    assert!(!lib.is_finished(nr(one)), "part way");
    assert!(lib.unfinish(nr(one)).is_none());
    let (_, w) = lib.record_page(nr(one), 19, 20, true, true, 2).unwrap().parts();
    assert!(w.finished && lib.is_finished(nr(one)) && !lib.is_finished(nr(two)));
    assert!(lib.record_page(nr(one), 19, 20, true, true, 3).is_none(), "the last page again: nothing new to save");
    let (_, w) = lib.record_page(nr(one), 4, 20, false, false, 4).unwrap().parts();
    assert!(lib.is_finished(nr(one)) && !w.finished, "read again, not to its end");
    assert_eq!(lib.progress(nr(one)), Some(0.2));
    let (marked, w) = lib.unfinish(nr(one)).map(|(marked, place)| (marked, place.watch())).unwrap();
    assert!(matches!(marked.mark(), Mark::Unfinished(6)));
    assert_eq!((w.finished, w.position), (false, 4.0), "the place stays");
    assert!(!lib.is_finished(nr(one)));
    // Two pages side by side are the first view and the last.
    let (_, w) = lib.record_page(nr(two), 0, 2, true, true, 5).unwrap().parts();
    assert!(w.finished, "a book of one view");
}

#[test]
fn books_can_be_shown_alone() {
    let sources = vec![Source { id: 1, path: "/b".into() }];
    let items = vec![
        entry(6, "/b/a.jpg", Kind::Image, 60, 6),
        entry(7, "/b/b.mp4", Kind::Video, 60, 7),
        entry(8, "/b/c.cbz", Kind::Book, 60, 8),
    ];
    let index = Index::build(&sources, items);
    let mut lib = Library::default();
    lib.replace(sources, index, Vec::new(), Vec::new());
    assert!(lib.has_books());
    assert_eq!(ids(&lib, &lib.shown(&Scope::All, Subfolders::Included, KindFilter::Books, SortBy::Name, None)), [8]);
    assert_eq!(lib.source_counts[0].of(KindFilter::Books), 1);
    assert_eq!(lib.count_kind(nrs(0..3), KindFilter::Books), 1);
    assert!(!sample().has_books());
}

#[test]
fn a_file_taken_off_continue_keeps_its_length() {
    let mut lib = sample();
    let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
    let (id, _) = lib.record(clip, 120.0, 600.0, false, 5).unwrap().parts();
    assert_eq!(lib.continue_entries(), vec![clip]);
    let (got, w) = lib.forget_place(clip, 0).unwrap().parts();
    assert_eq!((got, w.position, w.duration, w.at), (id, 0.0, Some(600.0), 5), "only the place goes");
    assert!(lib.continue_entries().is_empty());
    assert!(lib.forget_place(clip, 0).is_none(), "nothing more to forget");
    let other = lib.find(Path::new("/p/a.jpg")).unwrap();
    assert!(lib.forget_place(other, 0).is_none(), "a file never played");
}

#[test]
fn parts_watched_again_stand_out() {
    let mut lib = sample();
    let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
    lib.set_duration(5, 100.0);
    // Once through, a second at a time: flat, nothing to show.
    for s in 0..100 {
        lib.add_watched(clip, f64::from(s), 100.0, 1.0);
    }
    assert_eq!(lib.heat_profile(clip), None);
    // Seconds 40 to 49 again, twice.
    for _ in 0..2 {
        for s in 40..50 {
            lib.add_watched(clip, f64::from(s), 100.0, 1.0);
        }
    }
    let p = lib.heat_profile(clip).unwrap();
    assert_eq!(p.len(), HEAT_BINS);
    assert_eq!(p[45], 1.0);
    assert!((p[10] - 1.0 / 3.0).abs() < 1e-6);
    assert!(p[40] > p[30] && p[40] < 1.0, "the edges of the stretch are smoothed");
    assert!(lib.add_watched(clip, 120.0, 100.0, 1.0).is_none(), "past the end");
    assert!(lib.add_watched(clip, 10.0, 0.0, 1.0).is_none(), "length unknown");
}

#[test]
fn search_looks_below_the_library_folder() {
    use crate::query::Query;
    let lib = sample();
    let found = |text: &str, scope: &Scope| {
        let mut v = lib.shown(scope, Subfolders::Included, KindFilter::All, SortBy::Name, None);
        lib.search(&mut v, &Query::new(text, false));
        ids(&lib, &v)
    };
    assert_eq!(found("TRIP", &Scope::All), vec![2, 3, 4], "folder names match, in any case");
    assert_eq!(found("trip jpg", &Scope::All), vec![2, 4], "every word");
    assert_eq!(found("day2 d", &Scope::All), vec![4]);
    assert_eq!(found("/v", &Scope::All), Vec::<i64>::new(), "the library folder /v itself is not searched");
    assert_eq!(found("clip", &Scope::Favorites), vec![5], "within the list shown");
    assert_eq!(found("ｃｌｉｐ", &Scope::Folder("/p".into())), Vec::<i64>::new());
    assert_eq!(found("", &Scope::All), vec![1, 2, 3, 4, 5]);
    // A word that starts with a dot is an extension.
    assert_eq!(found(".jpg", &Scope::All), found("jpg", &Scope::All));
    assert_eq!(found(".pg", &Scope::All), Vec::<i64>::new());
    assert_eq!(found("trip -.JPG", &Scope::All), vec![3]);
    assert_eq!(found("clip.mkv", &Scope::All), vec![5]);
}

#[test]
fn a_word_may_be_in_the_name_or_the_prompt() {
    use crate::query::Query;
    let mut lib = sample();
    let found = |lib: &Library, text: &str| {
        let mut v = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
        lib.search(&mut v, &Query::new(text, false));
        ids(lib, &v)
    };
    assert_eq!(found(&lib, "fox"), Vec::<i64>::new());
    lib.learned.prompts.insert(2, crate::query::fold("A red fox, in the snow").into());
    lib.learned.prompts.insert(4, crate::query::fold("a lighthouse").into());
    lib.learned.prompts.insert(1, "".into());
    assert_eq!(found(&lib, "Fox"), vec![2]);
    assert_eq!(found(&lib, "trip fox"), vec![2], "one word in each");
    assert_eq!(found(&lib, "fox lighthouse"), Vec::<i64>::new(), "every word in one file");
    assert_eq!(found(&lib, "trip -fox"), vec![3, 4], "left out by its prompt");
    assert_eq!(found(&lib, "clip"), vec![5], "a file without a prompt goes by its name");
}

#[test]
fn a_prompt_kept_for_a_file_edited_since_is_not_taken() {
    let mut lib = sample();
    let (a, b) = (lib.entries[nr(0)].clone(), lib.entries[nr(1)].clone());
    let edited = rosier_media::media::Version { size: b.size + 1, ..b.version() };
    lib.take_prompts(HashMap::from([(a.id, (a.version(), "fox".into())), (b.id, (edited, "bear".into()))]));
    assert_eq!(lib.learned.prompts.keys().copied().collect::<Vec<_>>(), vec![a.id]);
    // What was read here meanwhile stays.
    lib.take_prompts(HashMap::from([(a.id, (a.version(), "old".into()))]));
    assert_eq!(&*lib.learned.prompts[&a.id], "fox");
}

/// A database read has no prompts, so those read earlier stay, but only
/// with the file they were read from.
#[test]
fn prompts_stay_with_their_files_across_a_read() {
    let source = Source { id: 1, path: "/p".into() };
    let entry = |id, path, size| entry(id, path, Kind::Image, size, 1);
    let mut lib = Library::default();
    let sources = std::slice::from_ref(&source);
    lib.apply(snapshot(sources, vec![entry(1, "/p/a.png", 1), entry(2, "/p/b.png", 1), entry(3, "/p/c.png", 1)]));
    for id in 1..=3 {
        lib.learned.prompts.insert(id, "fox".into());
    }
    // The second was edited, and the third's id went to another file.
    lib.apply(snapshot(sources, vec![entry(1, "/p/a.png", 1), entry(2, "/p/b.png", 2), entry(3, "/p/d.png", 1)]));
    assert_eq!(lib.learned.prompts.keys().copied().collect::<Vec<_>>(), vec![1]);
    assert_eq!(lib.unread(crate::library::Unread::Prompt).iter().map(|e| e.id).collect::<Vec<_>>(), vec![2, 3]);
    lib.source_removed(&HashSet::from([1]));
    assert!(lib.learned.prompts.is_empty());
}

/// Prints how long one keystroke's search takes over 200,000 files. Run it
/// with `cargo test --release search_takes -- --ignored --nocapture`.
#[test]
#[ignore = "measures time"]
fn search_takes_little_time_over_200k_files() {
    use crate::query::Query;
    for (series, volume, texts) in [
        (
            "Series",
            "Volume",
            ["s", "se", "series 1", "series 123 volume 07", "img_1999", "zzz", "zz|series 1|img_19", "s*1*7*9*zz"],
        ),
        (
            "シリーズ",
            "第巻",
            [
                "し",
                "シリ",
                "シリーズ 1",
                "しりーず 123 第巻 07",
                "img_1999",
                "ん",
                "ん|シリーズ 1|img_19",
                "し*1*7*9*zz",
            ],
        ),
    ] {
        let mut items: Vec<Entry> = (0..200_000)
            .map(|i| {
                let path = format!("/lib/{series} {:03}/{volume} {:02}/IMG_{i:06}.jpg", i / 1000, (i / 50) % 20);
                entry(i64::from(i) + 1, &path, Kind::Image, 1, 1)
            })
            .collect();
        items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
        let sources = vec![Source { id: 1, path: "/lib".into() }];
        let started = std::time::Instant::now();
        let index = Index::build(&sources, items);
        println!("index built in {:?}", started.elapsed());
        let mut lib = Library::default();
        lib.replace(sources, index, Vec::new(), Vec::new());
        for text in texts {
            let started = std::time::Instant::now();
            let mut v = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
            let listed = started.elapsed();
            lib.search(&mut v, &Query::new(text, false));
            println!("{text:?}: {} found, list {listed:?}, search {:?}", v.len(), started.elapsed() - listed);
        }
    }
}

#[test]
fn video_lengths_are_read_once() {
    let mut lib = sample();
    let ids_missing =
        |lib: &Library| lib.unread(crate::library::Unread::Length).iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(ids_missing(&lib), vec![3, 5], "only videos");
    lib.set_duration(5, 42.0);
    assert_eq!(ids_missing(&lib), vec![3]);
    assert_eq!(lib.duration(lib.find(Path::new("/v/clip.mkv")).unwrap()), Some(42.0));
}

#[test]
fn scope_kind_and_sort_pick_the_grid() {
    let lib = sample();
    let all = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Name, None);
    assert_eq!(ids(&lib, &all), vec![1, 2, 3, 4, 5]);
    let trip = lib.shown(&Scope::Folder("/p/trip".into()), Subfolders::Included, KindFilter::All, SortBy::Name, None);
    assert_eq!(ids(&lib, &trip), vec![2, 3, 4], "a folder includes its subfolders");
    let trip_only =
        lib.shown(&Scope::Folder("/p/trip".into()), Subfolders::Excluded, KindFilter::All, SortBy::Name, None);
    assert_eq!(ids(&lib, &trip_only), vec![2, 3], "or only its own files");
    let all_anyway = lib.shown(&Scope::All, Subfolders::Excluded, KindFilter::All, SortBy::Name, None);
    assert_eq!(ids(&lib, &all_anyway), vec![1, 2, 3, 4, 5], "the switch is for folders only");
    let videos = lib.shown(&Scope::All, Subfolders::Included, KindFilter::Videos, SortBy::Name, None);
    assert_eq!(ids(&lib, &videos), vec![3, 5]);
    let photos = lib.shown(&Scope::All, Subfolders::Included, KindFilter::Photos, SortBy::Size, None);
    assert_eq!(ids(&lib, &photos), vec![2, 1, 4], "largest first");
    let newest = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Date, None);
    assert_eq!(ids(&lib, &newest), vec![4, 5, 1, 3, 2], "newest first");
    let favs = lib.shown(&Scope::Favorites, Subfolders::Included, KindFilter::All, SortBy::Name, None);
    assert_eq!(ids(&lib, &favs), vec![5, 2], "favorites keep the order they were added");
}

#[test]
fn each_sort_runs_both_ways() {
    let mut lib = sample();
    let shown = |lib: &Library, scope: &Scope, sort, dir| {
        ids(lib, &lib.shown(scope, Subfolders::Included, KindFilter::All, sort, dir))
    };
    let (desc, asc) = (Some(Dir::Desc), Some(Dir::Asc));
    // mtimes: a 3, b 1, c.mp4 2, d 5, clip 4.
    assert_eq!(shown(&lib, &Scope::All, SortBy::Date, desc), vec![4, 5, 1, 3, 2]);
    assert_eq!(shown(&lib, &Scope::All, SortBy::Date, asc), vec![2, 3, 1, 5, 4]);
    assert_eq!(shown(&lib, &Scope::All, SortBy::Name, desc), vec![5, 4, 3, 2, 1]);
    assert_eq!(shown(&lib, &Scope::All, SortBy::Name, asc), vec![1, 2, 3, 4, 5]);
    assert_eq!(shown(&lib, &Scope::Favorites, SortBy::Name, desc), vec![2, 5], "the last added first");
    assert_eq!(shown(&lib, &Scope::Favorites, SortBy::Name, asc), vec![5, 2]);
    lib.learned.taken = HashMap::from([(1, 7), (2, 7), (4, 7)]);
    let photos = |dir| ids(&lib, &lib.shown(&Scope::All, Subfolders::Included, KindFilter::Photos, SortBy::Taken, dir));
    assert_eq!(photos(desc), vec![1, 2, 4], "the same date stays in path order");
    assert_eq!(photos(asc), vec![1, 2, 4]);
    let (a, b) = (lib.find(Path::new("/p/a.jpg")).unwrap(), lib.find(Path::new("/p/trip/b.jpg")).unwrap());
    let clip = lib.find(Path::new("/v/clip.mkv")).unwrap();
    let _ = lib.set_rating(a, 3);
    let _ = lib.set_rating(b, 5);
    let _ = lib.set_rating(clip, 3);
    assert_eq!(shown(&lib, &Scope::Rated, SortBy::Name, desc), vec![2, 1, 5], "the most stars first");
    assert_eq!(shown(&lib, &Scope::Rated, SortBy::Name, asc), vec![1, 5, 2], "equal stars in path order");
}

#[test]
fn a_sort_button_goes_down_up_then_off() {
    use SortBy::*;
    let off = (Name, None);
    let size_down = next_sort(off, Size);
    assert_eq!(size_down, (Size, Some(Dir::Desc)));
    let size_up = next_sort(size_down, Size);
    assert_eq!(size_up, (Size, Some(Dir::Asc)));
    assert_eq!(next_sort(size_up, Size), off);
    assert_eq!(next_sort(size_up, Date), (Date, Some(Dir::Desc)), "another button starts again");
    let name_down = next_sort(off, Name);
    assert_eq!(name_down, (Name, Some(Dir::Desc)), "the list's own order too");
    assert_eq!(next_sort(next_sort(name_down, Name), Name), off);
}

#[test]
fn a_folder_pane_plays_only_that_folder() {
    let lib = sample();
    let items = lib.items_for(&PaneSource::Folder("/p/trip".into()));
    assert_eq!(ids(&lib, &items), vec![2, 3]);
    assert_eq!(ids(&lib, &lib.items_for(&PaneSource::Favorites)), vec![5, 2]);
}

#[test]
fn rated_lists_three_stars_and_up_with_the_most_first() {
    let mut lib = sample();
    let at = |lib: &Library, p: &str| lib.find(Path::new(p)).unwrap();
    let (a, b, d, clip) =
        (at(&lib, "/p/a.jpg"), at(&lib, "/p/trip/b.jpg"), at(&lib, "/p/trip/day2/d.jpg"), at(&lib, "/v/clip.mkv"));
    assert!(matches!(lib.set_rating(a, 3).unwrap().mark(), Mark::Rating(1, 3)));
    let _ = lib.set_rating(b, 5);
    let _ = lib.set_rating(d, 2);
    let _ = lib.set_rating(clip, 9);
    assert_eq!((lib.rating(a), lib.rating(d), lib.rating(clip)), (3, 2, 5), "capped at 5");
    let rated = lib.shown(&Scope::Rated, Subfolders::Included, KindFilter::All, SortBy::Name, None);
    assert_eq!(ids(&lib, &rated), vec![2, 5, 1], "2 stars are left out; 5 before 3, path order within");
    assert_eq!(
        ids(&lib, &lib.shown(&Scope::Rated, Subfolders::Included, KindFilter::Photos, SortBy::Name, None)),
        vec![2, 1]
    );
    assert!(matches!(lib.set_rating(b, 0).unwrap().mark(), Mark::Rating(2, 0)));
    assert_eq!(lib.rating(b), 0);
    assert_eq!(ids(&lib, &lib.rated_entries()), vec![5, 1]);
    assert!(lib.set_rating(nr(99), 3).is_none());
}

#[test]
fn list_counts_match_the_lists() {
    let mut lib = sample();
    let at = |lib: &Library, p: &str| lib.find(Path::new(p)).unwrap();
    let (a, b, clip) = (at(&lib, "/p/a.jpg"), at(&lib, "/p/trip/b.jpg"), at(&lib, "/v/clip.mkv"));
    lib.toggle_favorite(a);
    lib.toggle_favorite(clip);
    let _ = lib.set_rating(b, 4);
    let _ = lib.set_rating(clip, 3);
    let _ = lib.toggle_hidden(b);
    // The lists are those opened after it was hidden.
    lib.marks.lingering.clear();
    for kind in [KindFilter::All, KindFilter::Photos, KindFilter::Videos, KindFilter::Books] {
        assert_eq!(
            lib.list_counts(kind),
            ListCounts {
                favorites: lib.count_kind(lib.favorite_entries().into_iter(), kind),
                unfinished: lib.shown(&Scope::Unfinished, Subfolders::Included, kind, SortBy::Name, None).len(),
                rated: lib.count_kind(lib.rated_entries().into_iter(), kind),
                continued: lib.count_kind(lib.continue_entries().into_iter(), kind),
                hidden: lib.hidden_entries().iter().filter(|&&i| kind.takes(lib.entries()[i].kind)).count(),
            },
            "{kind:?}"
        );
    }
    // Only the photo `b` is hidden.
    let hidden = [KindFilter::All, KindFilter::Photos, KindFilter::Videos].map(|k| lib.list_counts(k).hidden);
    assert_eq!(hidden, [1, 1, 0]);
}

#[test]
fn sorting_by_date_taken_falls_back_to_the_file_time() {
    let mut lib = sample();
    // mtimes: a 3, b 1, c.mp4 2, d 5, clip 4. b was taken last, d has
    // no date (0) and sorts by its mtime.
    let clock = rosier_media::camera::on_local_clock;
    lib.learned.taken = HashMap::from([(1, clock(100)), (2, clock(900)), (4, 0)]);
    let order = lib.shown(&Scope::All, Subfolders::Included, KindFilter::All, SortBy::Taken, None);
    assert_eq!(ids(&lib, &order), vec![2, 1, 4, 5, 3]);
    assert_eq!(
        ids(&lib, &lib.shown(&Scope::All, Subfolders::Included, KindFilter::Photos, SortBy::Taken, None)),
        vec![2, 1, 4]
    );
    // Pictures not read yet; videos are never read.
    lib.learned.taken.remove(&4);
    let todo: Vec<i64> = lib.unread(crate::library::Unread::Taken).iter().map(|e| e.id).collect();
    assert_eq!(todo, vec![4]);
}

#[test]
fn favorites_toggle_and_ignore_files_no_longer_indexed() {
    let mut lib = sample();
    let a = lib.find(Path::new("/p/a.jpg")).unwrap();
    assert!(!lib.is_favorite(a));
    assert!(matches!(lib.toggle_favorite(a).unwrap().mark(), Mark::Favorite(1, true)));
    assert!(lib.is_favorite(a));
    assert_eq!(lib.marks.favorites, vec![5, 2, 1]);
    assert!(matches!(lib.toggle_favorite(a).unwrap().mark(), Mark::Favorite(1, false)));
    assert_eq!(lib.marks.favorites, vec![5, 2]);
    assert!(lib.toggle_favorite(nr(99)).is_none());
    // id 5 leaves the index: it stays saved but is not shown.
    let kept: Vec<Entry> = lib.entries.iter().filter(|e| e.id != 5).cloned().collect();
    lib.set_index(Index::build(&lib.sources, kept));
    assert_eq!(ids(&lib, &lib.favorite_entries()), vec![2]);
    assert_eq!(lib.marks.favorites, vec![5, 2]);
}

/// A file dropped for a new one under its name gives its id away. The new
/// file, which SQLite may give the same id, starts with no marks.
#[test]
fn forgotten_ids_lose_their_marks() {
    let mut lib = sample();
    let a = lib.find(Path::new("/p/a.jpg")).unwrap();
    let id = lib.entries[a].id;
    lib.toggle_favorite(a);
    lib.marks.ratings.insert(id, 4);
    lib.marks.hidden.insert(id);
    lib.learned.shapes.insert(id, (3, 2));
    lib.apply_sync(&crate::db::SyncStats { replaced_ids: vec![id], ..Default::default() });
    assert!(!lib.is_favorite(a) && !lib.marks.favorites.contains(&id));
    assert!(
        !lib.marks.ratings.contains_key(&id)
            && !lib.marks.hidden.contains(&id)
            && !lib.learned.shapes.contains_key(&id)
    );
    // Others keep theirs.
    assert_eq!(lib.marks.favorites, vec![5, 2]);
}

#[test]
fn sidebar_counts_files_per_source_and_folder() {
    let lib = sample();
    assert_eq!(
        lib.source_counts,
        vec![Counts { all: 4, photos: 3, videos: 1, books: 0 }, Counts { all: 1, photos: 0, videos: 1, books: 0 }]
    );
    let trip = Counts { all: 3, photos: 2, videos: 1, books: 0 };
    let day2 = Counts { all: 1, photos: 1, videos: 0, books: 0 };
    assert_eq!(
        lib.side_folders[0],
        vec![
            SideFolder { name: "trip".into(), path: "/p/trip".into(), depth: 1, has_subfolders: true, count: trip },
            SideFolder {
                name: "day2".into(),
                path: "/p/trip/day2".into(),
                depth: 2,
                has_subfolders: false,
                count: day2
            },
        ]
    );
    assert_eq!((trip.of(KindFilter::Photos), trip.of(KindFilter::Videos), trip.of(KindFilter::All)), (2, 1, 3));
    let all: Vec<EntryIx> = lib.entries.numbers().collect();
    assert_eq!(lib.count_kind(all.into_iter(), KindFilter::Videos), 2);
    assert!(lib.side_folders[1].is_empty(), "files at a source's root make no folder row");
}

#[test]
fn sidebar_folders_form_a_tree_at_any_depth() {
    let mut items = vec![
        entry(1, "/s/a/x/1.jpg", Kind::Image, 1, 1),
        entry(2, "/s/a b/2.jpg", Kind::Image, 1, 1),
        entry(3, "/s/a/y/z/3.mp4", Kind::Video, 1, 1),
        entry(4, "/s/b10/4.jpg", Kind::Image, 1, 1),
        entry(5, "/s/b9/5.jpg", Kind::Image, 1, 1),
    ];
    items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
    let sources = vec![Source { id: 1, path: "/s".into() }];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    let rows: Vec<(String, usize, bool, usize)> =
        lib.side_folders[0].iter().map(|f| (under_s(&f.path), f.depth, f.has_subfolders, f.count.all)).collect();
    assert_eq!(
        rows.iter().map(|(p, d, h, c)| (p.as_str(), *d, *h, *c)).collect::<Vec<_>>(),
        vec![
            ("a", 1, true, 2),
            ("a/x", 2, false, 1),
            ("a/y/z", 2, false, 1),
            ("a b", 1, false, 1),
            ("b9", 1, false, 1),
            ("b10", 1, false, 1),
        ],
        "each folder before its subfolders; a folder holding only folders still has a row"
    );
    let names: Vec<&str> = lib.side_folders[0].iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["a", "x", "y/z", "a b", "b9", "b10"], "y has no files and one subfolder: one row");
}

/// A folder's path under the test source "/s", with "/" between names
/// on every OS (Windows writes "\\").
fn under_s(path: &Path) -> String {
    path.strip_prefix("/s").unwrap().to_string_lossy().replace('\\', "/")
}

#[test]
fn a_chain_of_single_folders_takes_one_row() {
    let items = vec![
        entry(1, "/s/2024/trip/day1/1.jpg", Kind::Image, 1, 1),
        entry(2, "/s/2024/trip/day2/2.jpg", Kind::Image, 1, 1),
        entry(3, "/s/old/scans/3.jpg", Kind::Image, 1, 1),
        entry(4, "/s/old/4.jpg", Kind::Image, 1, 1),
    ];
    let sources = vec![Source { id: 1, path: "/s".into() }];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    let rows: Vec<(&str, String, usize, bool)> =
        lib.side_folders[0].iter().map(|f| (f.name.as_str(), under_s(&f.path), f.depth, f.has_subfolders)).collect();
    assert_eq!(
        rows.iter().map(|(n, p, d, h)| (*n, p.as_str(), *d, *h)).collect::<Vec<_>>(),
        vec![
            ("2024/trip", "2024/trip", 1, true),
            ("day1", "2024/trip/day1", 2, false),
            ("day2", "2024/trip/day2", 2, false),
            ("old", "old", 1, true),
            ("scans", "old/scans", 2, false),
        ],
        "the row opens the deepest folder of the chain; a folder with its own files keeps its row"
    );
}

#[test]
fn a_closed_folder_hides_every_folder_below_it() {
    let items = vec![
        entry(1, "/s/a/b/c/1.jpg", Kind::Image, 1, 1),
        entry(2, "/s/a/d/2.jpg", Kind::Image, 1, 1),
        entry(3, "/s/e/3.jpg", Kind::Image, 1, 1),
    ];
    let sources = vec![Source { id: 1, path: "/s".into() }];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    let open = |dirs: &[&str]| dirs.iter().map(|d| Path::new("/s").join(d)).collect::<HashSet<_>>();
    let listed = |lib: &Library, dirs: &[&str]| {
        lib.listed_folders(0, &open(dirs)).into_iter().map(|(_, f)| under_s(&f.path)).collect::<Vec<_>>()
    };
    assert_eq!(listed(&lib, &["a/d"]), ["a", "e"], "a closed folder hides every row below it, open or not");
    // b holds only c, so they share a row.
    assert_eq!(listed(&lib, &["a"]), ["a", "a/b/c", "a/d", "e"], "an open folder lists its subfolders");
    let items = vec![
        entry(1, "/s/a/b/1.jpg", Kind::Image, 1, 1),
        entry(2, "/s/a/b/c/2.jpg", Kind::Image, 1, 1),
        entry(3, "/s/a/d/3.jpg", Kind::Image, 1, 1),
    ];
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    assert_eq!(listed(&lib, &["a"]), ["a", "a/b", "a/d"], "not theirs");
    assert_eq!(listed(&lib, &["a", "a/b"]), ["a", "a/b", "a/b/c", "a/d"]);
    let places: Vec<usize> = lib.listed_folders(0, &open(&["a"])).into_iter().map(|(k, _)| k).collect();
    assert_eq!(places, [0, 1, 3], "each row keeps its place in the whole list");
}

#[test]
fn hiding_a_file_takes_it_off_every_folder_above_it() {
    let mut lib = sample();
    let d = lib.find(Path::new("/p/trip/day2/d.jpg")).unwrap();
    let alls = |lib: &Library| lib.side_folders[0].iter().map(|f| f.count.all).collect::<Vec<_>>();
    assert_eq!(alls(&lib), vec![3, 1]);
    let _ = lib.toggle_hidden(d);
    assert_eq!(alls(&lib), vec![2, 0]);
    assert_eq!(lib.source_counts[0].all, 3);
    let _ = lib.toggle_hidden(d);
    assert_eq!(alls(&lib), vec![3, 1]);
}

#[test]
fn folders_whose_files_interleave_still_play_in_order() {
    // "A" and "a" sort together, so their files alternate.
    let mut items = vec![
        entry(1, "/s/A/1.jpg", Kind::Image, 1, 1),
        entry(2, "/s/a/2.jpg", Kind::Image, 1, 1),
        entry(3, "/s/A/3.jpg", Kind::Image, 1, 1),
        entry(4, "/s/a/4.jpg", Kind::Image, 1, 1),
    ];
    items.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
    let sources = vec![Source { id: 1, path: "/s".into() }];
    let mut lib = Library::default();
    lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
    assert_eq!(ids(&lib, &lib.items_for(&PaneSource::Folder("/s/A".into()))), vec![1, 3]);
    assert_eq!(ids(&lib, &lib.items_for(&PaneSource::Folder("/s/a".into()))), vec![2, 4]);
    assert_eq!(lib.source_counts[0].all, 4);
    assert!(lib.items_for(&PaneSource::Folder("/nowhere".into())).is_empty());
}

#[test]
fn find_locates_entries_by_path() {
    let lib = sample();
    assert_eq!(lib.path(lib.find(Path::new("/p/trip/c.mp4")).unwrap()), Some(Path::new("/p/trip/c.mp4")));
    assert_eq!(lib.find(Path::new("/p/zzz.jpg")), None);
    assert_eq!(lib.path(nr(99)), None);
}

/// What is watched while the library is read is kept when it arrives. A profile that is not whole
/// or not a number is left out.
#[test]
fn what_is_watched_while_the_library_is_read_stays() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let items = || vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1), entry(2, "/a/2.mp4", Kind::Video, 1, 1)];
    let dur = HEAT_BINS as f64;
    let mut lib = Library::default();
    lib.apply(snapshot(&sources, items()));
    lib.add_watched(nr(0), 7.5, dur, 2.0);
    let given = [lib.heat_to_save(1, lib.entries[nr(0)].version()).unwrap()];
    let mut elsewhere = vec![0.0; HEAT_BINS];
    (elsewhere[3], elsewhere[7]) = (1.0, 0.5);
    let read = Snapshot { heat: HashMap::from([(1, elsewhere.clone())]), ..snapshot(&sources, items()) };
    take(&mut lib, read, &given);
    elsewhere[7] = 2.0;
    assert_eq!(lib.watched.heat[&1], elsewhere);
    let not_a_number = [vec![f32::NAN], vec![1.0; HEAT_BINS - 1]].concat();
    let broken = HashMap::from([(1, vec![1.0; 3]), (2, not_a_number)]);
    lib.apply(Snapshot { heat: broken, ..snapshot(&sources, items()) });
    assert!(lib.watched.heat.is_empty());
    lib.add_watched(nr(0), dur - 0.5, dur, 1.0);
}

/// Stars given here while the library is read say nothing of the other marks of that file, which
/// another rosier may have made.
#[test]
fn stars_leave_the_other_marks_of_a_file_to_the_read() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let items = || vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1)];
    let mut lib = Library::default();
    lib.apply(snapshot(&sources, items()));
    let given = [lib.set_rating(nr(0), 4).unwrap()];
    let read = Snapshot {
        favorites: vec![1],
        hidden: HashSet::from([1]),
        loops: HashMap::from([(1, (1.0, 2.0))]),
        ..snapshot(&sources, items())
    };
    take(&mut lib, read, &given);
    assert_eq!((lib.rating(nr(0)), lib.is_favorite(nr(0)), lib.is_hidden(nr(0))), (4, true, true));
    assert_eq!(lib.loop_of(nr(0)), Some((1.0, 2.0)));
}

/// When a video is written over while the library is read, the new one does not get the place, the
/// loop and the watched parts of the old one. It does get the stars.
#[test]
fn what_is_of_a_video_does_not_go_to_the_next_version() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let mut lib = Library::default();
    lib.apply(snapshot(&sources, vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1)]));
    let place = lib.record(nr(0), 30.0, 60.0, false, 1).unwrap();
    lib.add_watched(nr(0), 30.0, 60.0, 9.0);
    let given = [
        place.into(),
        lib.heat_to_save(1, lib.entries[nr(0)].version()).unwrap(),
        lib.set_loop(nr(0), Some((1.0, 2.0))).unwrap(),
        lib.set_rating(nr(0), 5).unwrap(),
    ];
    take(&mut lib, snapshot(&sources, vec![entry(1, "/a/1.mp4", Kind::Video, 2, 2)]), &given);
    assert_eq!((lib.resume_at(nr(0)), lib.loop_of(nr(0)), lib.watched.heat.len()), (None, None, 0));
    assert_eq!(lib.rating(nr(0)), 5);
}

/// A video finished in another rosier, or not any more, stays so when only the place in it changed
/// here. It keeps the place it has there when only the mark was taken off here.
#[test]
fn a_place_and_the_end_of_a_video_are_kept_apart() {
    let sources = vec![Source { id: 1, path: PathBuf::from("/a") }];
    let of = |position, finished| Watch { duration: Some(60.0), position, at: 1, finished };
    let items = || vec![entry(1, "/a/1.mp4", Kind::Video, 1, 1)];
    let read = |w| Snapshot { watch: HashMap::from([(1, w)]), ..snapshot(&sources, items()) };
    for (here, there) in [(false, true), (true, false)] {
        let mut lib = Library::default();
        lib.apply(read(of(0.0, here)));
        let place = lib.record(nr(0), 30.0, 60.0, false, 2).unwrap();
        let given = [place.into()];
        take(&mut lib, read(of(0.0, there)), &given);
        assert_eq!((lib.resume_at(nr(0)), lib.is_finished(nr(0))), (Some(30.0), there));
    }
    let mut lib = Library::default();
    lib.apply(read(of(0.0, true)));
    let given = [lib.unfinish(nr(0)).unwrap().0];
    take(&mut lib, read(of(40.0, true)), &given);
    assert_eq!((lib.resume_at(nr(0)), lib.is_finished(nr(0))), (Some(40.0), false));
}

#[test]
fn delayed_desktop_edits_follow_only_this_writer() {
    use crate::saver::{Order, Writer};
    use std::sync::Arc;
    let dir = rosier_media::test_dir::TempDir::new("delayed");
    let path = dir.0.join("library.db");
    let mut db = db::initialize(&path).unwrap();
    std::fs::write(dir.0.join("video.mp4"), b"film").unwrap();
    db::add_source(&db, &dir.0).unwrap();
    let source = db::sources(&db).unwrap().remove(0);
    db::sync_source(&mut db, &source).unwrap();
    let mut writer = Writer::new(path.clone());
    let mut lib = Library::default();
    let read = || {
        let tx = db.transaction().unwrap();
        Snapshot::of(&tx, &[], db::sources(&tx).unwrap(), db::visible_items(&tx).unwrap()).unwrap()
    };
    lib.apply(read());
    let other = db::open(&path).unwrap();
    let before = db.data_version().unwrap();
    for (n, stars) in [(1, 2), (2, 4)] {
        writer.give(Order::Mark(n, Arc::new(lib.marked(Mark::Rating(1, stars)))));
    }
    assert!(writer.save().is_empty());
    assert_ne!(db.data_version().unwrap(), before);
    assert_eq!(db::ratings(&db).unwrap()[&1], 4);
    let delayed = lib.place(1, Watch { position: 20., at: 99, ..Watch::default() });
    db::set_rating(&other, 1, 1).unwrap();
    db::set_position(&other, 1, &Watch { position: 10., at: 1, ..Watch::default() }).unwrap();
    writer.give(Order::Mark(3, Arc::new(lib.marked(Mark::Rating(1, 5)))));
    writer.give(Order::Mark(4, Arc::new(delayed.into())));
    writer.give(Order::Mark(5, Arc::new(lib.marked(Mark::Favorite(1, true)))));
    let errors = writer.save();
    assert_eq!(errors.len(), 2);
    assert!(errors[0].contains("revision 3"));
    assert!(errors[1].contains("revision 1"));
    assert_eq!(db::ratings(&db).unwrap()[&1], 1);
    assert_eq!(db::watch(&db).unwrap()[&1].position, 10.);
    assert_eq!(db::favorites(&db).unwrap(), [1]);
    lib.apply(read());
    writer.give(Order::Mark(6, Arc::new(lib.marked(Mark::Rating(1, 5)))));
    assert!(writer.save().is_empty());
    assert_eq!(db::ratings(&db).unwrap()[&1], 5);
}

/// A library with one video, a writer for it and a way to read it back, for the tests below.
fn one_video(dir: &rosier_media::test_dir::TempDir) -> (std::path::PathBuf, db::Store) {
    let path = dir.0.join("library.db");
    let mut db = db::initialize(&path).unwrap();
    std::fs::write(dir.0.join("video.mp4"), b"film").unwrap();
    db::add_source(&db, &dir.0).unwrap();
    let source = db::sources(&db).unwrap().remove(0);
    db::sync_source(&mut db, &source).unwrap();
    (path, db)
}

fn read_back(db: &mut db::Store) -> Snapshot {
    let tx = db.transaction().unwrap();
    Snapshot::of(&tx, &[], db::sources(&tx).unwrap(), db::visible_items(&tx).unwrap()).unwrap()
}

#[test]
fn stars_given_before_the_library_is_read_are_followed_by_the_next() {
    use crate::saver::{Order, Writer};
    use std::sync::Arc;
    let dir = rosier_media::test_dir::TempDir::new("early stars");
    let (path, mut db) = one_video(&dir);
    let mut writer = Writer::new(path);
    // Read with no stars yet, and the stars given before that read arrives.
    let read = read_back(&mut db);
    let early = Library::default();
    writer.give(Order::Mark(1, Arc::new(early.marked(Mark::Rating(1, 2)))));
    assert!(writer.save().is_empty());
    let mut lib = Library::default();
    lib.apply(read);
    writer.give(Order::Mark(2, Arc::new(lib.marked(Mark::Rating(1, 4)))));
    assert!(writer.save().is_empty());
    assert_eq!(db::ratings(&db).unwrap()[&1], 4);
}

#[test]
fn places_held_up_in_the_saver_follow_each_other_after_another_program_saved_one() {
    use crate::saver::{Order, Writer};
    use std::sync::Arc;
    let dir = rosier_media::test_dir::TempDir::new("held places");
    let (path, mut db) = one_video(&dir);
    let mut writer = Writer::new(path.clone());
    let mut lib = Library::default();
    lib.apply(read_back(&mut db));
    let other = db::open(&path).unwrap();
    db::set_position(&other, 1, &Watch { position: 10., at: 1, ..Watch::default() }).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    // Two places seen while playing, after the other program's save, saved together later.
    let first = lib.place(1, Watch { position: 20., at: 2, ..Watch::default() });
    let second = lib.place(1, Watch { position: 21., at: 3, ..Watch::default() });
    writer.give(Order::Mark(1, Arc::new(first.into())));
    writer.give(Order::Mark(2, Arc::new(second.into())));
    assert_eq!(writer.save(), Vec::<String>::new());
    assert_eq!(db::watch(&db).unwrap()[&1].position, 21.);
}
