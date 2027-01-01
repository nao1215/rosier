//! A canary for private mode. Words that only private mode saw are given to all it keeps
//! (names of folders, files, pages, tags, searches, a note) and then looked for in all
//! rosier leaves on the disk after it quits. The marks the user gives to files of the
//! library are looked for too, as those stay (decided 2027-01-01).

use super::*;
use crate::board::Source;

/// In every name private mode sees, and so in none rosier may keep.
const GONE: &str = "ZQXLEAK1";
/// In the names of files of the library that are only opened in private mode. The library
/// lists them, but nothing of history may name them.
const SEEN: &str = "ZQXSEEN1";
/// A tag made outside private mode, which stays.
const KEEP: &str = "ZQXKEEP1";

/// A video of a few minutes, where a place can be kept.
fn film(to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/screens/replaced/long.webm"), to).unwrap();
}

fn book(to: &Path, pages: &[String]) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let page = png(60, 90, 80);
    let files: Vec<(&str, &[u8])> = pages.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    rosier_media::book::tests::zip_of(to, &files);
}

/// Makes a tag `name` in the sidebar, as the user does.
fn make_tag(h: &mut Harness, name: &str) {
    super::saved::press(h, "side-tag-new", gpui::MouseButton::Left);
    h.cx.simulate_input(name);
    h.settle();
    h.keys("enter");
    assert!(h.read(|r| r.base.lib.marks.tags().names().iter().any(|n| n == name)), "{name} is made");
}

/// The number the library has for `path` now. It changes as the library is read again.
fn ix(r: &Rosier, path: &Path) -> EntryIx {
    r.base.lib.find(path).unwrap_or_else(|| panic!("{} is listed", path.display()))
}

fn put_tag(h: &mut Harness, path: &Path, name: &str) {
    h.update(|r, cx| {
        let i = ix(r, path);
        r.browser.select(i);
        r.browser.tag_chosen(
            On::test(),
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &mut r.base.tagging,
            &r.base.ingest,
            name,
            true,
            cx,
        );
    });
}

/// Plays `path` in pane 0 and waits for its first frame.
fn play(h: &mut Harness, path: &Path) {
    h.update(|r, cx| r.play_in_pane(0, ix(r, path), cx));
    assert!(h.wait_frame(0), "{}", path.display());
}

/// Gives `path` stars, a heart and a turn.
fn mark(h: &mut Harness, path: &Path, stars: u8, quarters: u8) {
    h.update(|r, cx| {
        let i = ix(r, path);
        r.browser.set_rating(On::test(), &mut r.base, i, stars, cx);
        r.marker().toggle_favorite(On::test(), i, cx);
        let turned = r.base.lib.turn(i, quarters);
        r.base.keep(turned);
    });
}

/// Plays the video `path` in pane 0 a while on from its start, and notes where it is.
fn watch(h: &mut Harness, path: &Path) {
    play(h, path);
    h.update(|r, _| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .seek_by(30.0);
    });
    let on = |r: &Rosier| r.viewer.panes[0].play.video.as_ref().map(|v| v.status().0).filter(|&t| t > 5.0);
    assert!(h.wait_for(on).is_some(), "{} plays on", path.display());
    h.update(|r, cx| {
        r.tick(cx);
        r.save_video_places();
    });
}

/// Every file `Home::all` names, and all in the folders it names.
fn written(home: &crate::home::Home) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut left = home.all();
    while let Some(p) = left.pop() {
        if p.is_dir() {
            left.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        } else if let Ok(bytes) = std::fs::read(&p) {
            out.push((p, bytes));
        }
    }
    out
}

/// Where `word` is in `bytes`, with what is around it.
fn found(bytes: &[u8], word: &str) -> Option<String> {
    let at = bytes.windows(word.len()).position(|w| w == word.as_bytes())?;
    let around = &bytes[at.saturating_sub(48)..(at + word.len() + 48).min(bytes.len())];
    let text: String = String::from_utf8_lossy(around).chars().map(|c| if c.is_control() { '.' } else { c }).collect();
    Some(format!("at {at}: {text}"))
}

/// Each row of the table `name`, its text and blobs as text.
fn rows(conn: &rusqlite::Connection, name: &str) -> Vec<String> {
    let mut st = conn.prepare(&format!("SELECT * FROM {name}")).unwrap();
    let n = st.column_count();
    let mut q = st.query([]).unwrap();
    let mut out = Vec::new();
    while let Some(row) = q.next().unwrap() {
        let cells = (0..n).map(|k| match row.get_ref(k).unwrap() {
            rusqlite::types::ValueRef::Text(t) | rusqlite::types::ValueRef::Blob(t) => {
                String::from_utf8_lossy(t).into_owned()
            }
            rusqlite::types::ValueRef::Integer(v) => v.to_string(),
            rusqlite::types::ValueRef::Real(v) => v.to_string(),
            rusqlite::types::ValueRef::Null => String::new(),
        });
        out.push(cells.collect::<Vec<_>>().join("|"));
    }
    out
}

/// A picture, a book and a video of the library are marked and looked at outside private
/// mode and in it. In private mode a folder is dropped, its files opened, marked, tagged and
/// put on the board, a book read on, videos watched, a tag made, a search kept and a note
/// written. Once rosier has quit, nothing it leaves on the disk names any of it, and the marks
/// of the library's files are there.
#[gpui::test]
fn private_mode_leaves_no_word_behind(cx: &mut TestAppContext) {
    let video = rosier_media::mpv::can_load();
    let dir = TempDir::new("canary");
    let src = library(&dir.0);
    book(&src.join(format!("books/{SEEN}.cbz")), &(1..=6).map(|k| format!("{k:02}.png")).collect::<Vec<_>>());
    if video {
        film(&src.join(format!("films/{SEEN}.webm")));
    }
    let secret = dir.0.join(format!("{GONE}_folder"));
    picture(&secret.join(format!("{GONE}_a.png")), 30, 20, 1);
    book(&secret.join(format!("{GONE}_book.cbz")), &(1..=6).map(|k| format!("{GONE}_p{k:02}.png")).collect::<Vec<_>>());
    if video {
        film(&secret.join(format!("{GONE}_clip.webm")));
    }
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    let src = rosier_media::media::canonical_or_original(&src);
    let (kept_before, kept_in) = (src.join("trip/img_0.jpg"), src.join("trip/img_1.jpg"));
    let seen_book = src.join(format!("books/{SEEN}.cbz"));
    let seen_film = src.join(format!("films/{SEEN}.webm"));
    let listed = |h: &mut Harness, p: &Path| {
        let there = h.wait_for(|r| r.base.lib.find(p).filter(|_| !r.base.ingest.is_reading()).map(|_| ()));
        assert!(there.is_some(), "{} is listed", p.display());
    };
    listed(&mut h, &seen_book);

    // Outside private mode, marks on a file of the library.
    make_tag(&mut h, KEEP);
    put_tag(&mut h, &kept_before, KEEP);
    mark(&mut h, &kept_before, 4, 1);

    h.keys("ctrl-shift-n");
    assert!(h.read(|r| r.base.record.private().on()));
    // Marks given in it to a file of the library stay too.
    put_tag(&mut h, &kept_in, KEEP);
    mark(&mut h, &kept_in, 2, 3);

    // A folder dropped, and all that is done with it.
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    let secret = secret.canonicalize().unwrap();
    let (photo, secret_book) = (secret.join(format!("{GONE}_a.png")), secret.join(format!("{GONE}_book.cbz")));
    listed(&mut h, &photo);
    let tag = format!("{GONE}tag");
    make_tag(&mut h, &tag);
    // Only on a file of the folder. One that a file of the library has stays with it (see the
    // table `tag` in db.rs).
    put_tag(&mut h, &photo, &tag);
    mark(&mut h, &photo, 5, 1);
    play(&mut h, &photo);
    for path in [&secret_book, &seen_book] {
        h.update(|r, cx| r.play_in_pane(0, ix(r, path), cx));
        let open = |r: &Rosier| {
            let book = r.viewer.panes[0].reading.book.as_ref()?;
            (r.base.lib.path(book.entry) == Some(path.as_path())).then_some(())
        };
        assert!(h.wait_for(open).is_some(), "{} opens", path.display());
        h.keys("left left");
        h.update(|r, cx| {
            r.viewer
                .reader_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    0,
                )
                .toggle_bookmark(cx);
            r.tick(cx);
        });
    }
    if video {
        watch(&mut h, &secret.join(format!("{GONE}_clip.webm")));
        watch(&mut h, &seen_film);
    }
    h.keys("escape");

    // The board of private mode, with a note and pictures of both.
    let mut board = super::board::open_of(h, cx);
    board.put(&["trip/img_3.jpg"]);
    board.h.update(|r, cx| {
        let source = vec![Source { path: photo.clone(), page: None }];
        let b = &mut r.base;
        r.boards.put(On::test(), &b.lib, &b.nav, &mut b.ingest, &b.record, &b.home, source, cx);
    });
    board.settle();
    board.keys("n");
    board.board.simulate_input(&format!("{GONE}note"));
    board.keys("escape");
    assert!(board.items().iter().any(|i| i.note.contains(GONE)), "the note is written");
    let super::board::Open { mut h, view, board } = board;
    drop((view, board));

    // A search left in the box. Private mode offers no button to keep one, so it is kept the
    // way the button would.
    h.keys("ctrl-f");
    h.cx.simulate_input(GONE);
    h.settle();
    assert!(crate::ui::drawn_bounds("search-keep").is_none(), "no search is kept in private mode");
    h.update(|r, _| {
        let used = r.base.lib.kept.search_used_at(crate::app::now_secs() * 1000);
        let search = crate::saved::Search {
            name: format!("{GONE}saved"),
            text: GONE.into(),
            kind: KindFilter::All,
            orientation: crate::library::Orientation::All,
            used,
        };
        let marked = r.base.lib.change_searches(crate::saved::Change::New(search));
        r.base.keep([marked]);
    });
    h.update(|r, cx| {
        r.tick(cx);
        r.save_video_places();
        r.save_session();
    });

    // Quit in private mode, and start again, which forgets what a quit may have left.
    let id = |r: &Rosier, p: &Path| r.base.lib.entries()[ix(r, p)].id;
    let ids = h.read(|r| [id(r, &kept_before), id(r, &kept_in)]);
    let seen_ids: Vec<i64> = h.read(|r| {
        let films = video.then_some(&seen_film);
        [&seen_book].into_iter().chain(films).map(|p| id(r, p)).collect()
    });
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert!(!h.read(|r| r.base.record.private().on()));
    let dir = h.close();
    let home = crate::home::Home::at(dir.0.join("data/rosier.db"));

    // What is on the disk, read before the database is opened again.
    let files = written(&home);
    assert!(files.iter().any(|(p, _)| p == home.db()), "the database is read");
    let mut leaks = Vec::new();
    for (path, bytes) in &files {
        let words: &[&str] = if *path == home.session() { &[GONE, SEEN] } else { &[GONE] };
        for word in words {
            leaks.extend(found(bytes, word).map(|f| format!("{} {f}", path.display())));
        }
    }
    let conn = rusqlite::Connection::open_with_flags(home.db(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    for table in crate::db::TABLES {
        let history = matches!(table.holds, crate::db::Holds::History);
        for row in rows(&conn, table.name) {
            if row.contains(GONE) || history && row.contains(SEEN) {
                leaks.push(format!("table {}: {row}", table.name));
            }
        }
    }
    // Where the books and the video of the library were read to in private mode.
    for id in seen_ids {
        let place: Option<f64> =
            conn.query_row("SELECT position FROM watch WHERE item_id = ?1", [id], |r| r.get(0)).ok();
        if place.is_some_and(|p| p != 0.0) {
            leaks.push(format!("watch: item {id} at {place:?}"));
        }
        let heat = conn.query_row("SELECT COUNT(*) FROM heat WHERE item_id = ?1", [id], |r| r.get::<_, i64>(0));
        if heat.unwrap() != 0 {
            leaks.push(format!("heat: item {id}"));
        }
    }
    assert!(leaks.is_empty(), "private mode left behind:\n{}", leaks.join("\n"));

    // The marks of the library's files are there.
    let (stars, hearts) = (crate::db::ratings(&conn).unwrap(), crate::db::favorites(&conn).unwrap());
    let (turns, tags) = (crate::db::turns(&conn).unwrap(), crate::db::tags(&conn).unwrap());
    assert_eq!((stars.get(&ids[0]), stars.get(&ids[1])), (Some(&4), Some(&2)), "the stars");
    assert!(hearts.contains(&ids[0]) && hearts.contains(&ids[1]), "the hearts");
    assert_eq!((turns.get(&kept_before), turns.get(&kept_in)), (Some(&1), Some(&3)), "the turns");
    assert_eq!(tags.get(KEEP), Some(&ids.into_iter().collect()), "the tag");
    assert!(tags.keys().all(|t| !t.contains(GONE)), "{tags:?}");
}
