//! Random steps through the real view, with keys, splits, private mode and
//! files that come and go.
//!
//! After each one the state must hold together, and at the end every pane must
//! show the file it is on.

use super::*;
use crate::library::PaneSource;
use crate::media::Kind;
use crate::queue::Rng;

const KEYS: [&str; 67] = [
    "delete",
    "ctrl-z",
    "ctrl-z",
    "right",
    "right",
    "right",
    "left",
    "left",
    "down",
    "up",
    "home",
    "end",
    "pagedown",
    "pageup",
    "enter",
    "enter",
    "enter",
    "escape",
    "escape",
    "1",
    "1",
    "2",
    "2",
    "4",
    "4",
    "tab",
    "tab",
    "e",
    "y",
    "z",
    "b",
    "b",
    "shift-b",
    "d",
    "r",
    "r",
    "s",
    "space",
    "f",
    "f",
    "m",
    "v",
    "i",
    "o",
    "0",
    "p",
    "=",
    "-",
    "<",
    ">",
    "[",
    "]",
    "ctrl-r",
    "ctrl-3",
    "ctrl-0",
    "ctrl-b",
    "ctrl-shift-n",
    "ctrl-shift-n",
    "a",
    "c",
    "x",
    "n",
    ",",
    ".",
    "backspace",
    "shift-tab",
    "ctrl-a",
];

/// Says the steps taken when the test fails, to go through them by hand.
struct Steps(u64, Vec<String>);

impl Drop for Steps {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("seed {}, after {} steps: {}", self.0, self.1.len(), self.1.join(" | "));
        }
    }
}

/// Checks what must hold whatever was done before.
fn check(r: &Rosier) {
    let files = r.lib.entries.len();
    assert!([1, 2, 4].contains(&r.panes.len()), "{} panes", r.panes.len());
    assert!(r.focused < r.panes.len(), "focus on pane {} of {}", r.focused, r.panes.len());
    let mut places: Vec<usize> = r.panes.iter().map(|p| p.place).chain(r.set_aside.keys().copied()).collect();
    places.sort_unstable();
    assert!(places.windows(2).all(|w| w[0] != w[1]), "one place twice: {places:?}");
    assert!(places.iter().all(|&p| p < 4), "{places:?}");
    for (ix, p) in r.panes.iter().enumerate() {
        assert!(p.items.iter().all(|&i| i < files), "pane {ix} lists a file past the library's");
        assert_eq!(p.items.iter().collect::<HashSet<_>>().len(), p.items.len(), "pane {ix} lists a file twice");
        assert!(p.items.is_empty() || p.pos < p.items.len(), "pane {ix} at {} of {}", p.pos, p.items.len());
        // Its last file found gone from disk, a pane says so and keeps its
        // source until the rescan that follows.
        let told = p.source.is_some() && p.error.is_some();
        assert!(told || p.source.is_some() != p.items.is_empty(), "pane {ix} has a source or files, not both");
        assert!(p.shown.is_none_or(|i| i < files), "pane {ix} shows a file past the library's");
        assert!(p.book.as_ref().is_none_or(|b| Some(b.entry) == p.current()), "pane {ix} is in another file's book");
        if p.source == Some(PaneSource::Favorites) {
            assert!(p.items.iter().all(|&i| r.lib.is_favorite(i)), "pane {ix} keeps a file that is no favorite");
        }
        if let Some(order) = &p.unshuffled {
            let set = |v: &[usize]| v.iter().copied().collect::<HashSet<_>>();
            assert_eq!(set(order), set(&p.items), "pane {ix}: two orders of the same files");
        }
    }
    if r.sync_settings && r.screen == Screen::Split {
        let mut set = r.panes.iter().filter(|p| p.source.is_some()).map(|p| p.shared_settings());
        if let Some(first) = set.next() {
            assert!(set.all(|s| s == first), "in sync, but the settings differ");
        }
    }
    for menu in [r.pane_menu.map(|m| m.0), r.stars_open, r.vol_open] {
        assert!(menu.is_none_or(|ix| ix < r.panes.len()), "the menu of a pane that went");
    }
    assert!(r.lib.loops.values().all(|(a, b)| 0.0 <= *a && a < b), "{:?}", r.lib.loops);
    assert!(r.selected.is_none_or(|i| i < files), "a file past the library's is selected");
    assert!(r.shown.iter().all(|&i| i < files), "the grid lists a file past the library's");
}

/// Takes a random step and returns what it was.
fn step(h: &mut Harness, rng: &mut Rng, made: &mut usize) -> String {
    let src = h._dir.0.join("Pictures");
    match rng.below(64) {
        0..=2 => {
            let (pane, i) = (rng.below(4), rng.below(1000));
            h.update(|r, cx| {
                if !r.lib.entries.is_empty() {
                    r.play_in_pane(pane % r.panes.len(), i % r.lib.entries.len(), cx);
                }
            });
            format!("play {i} in {pane}")
        }
        3 => {
            *made += 1;
            let to = ["trip", "pngs", "new"][rng.below(3)];
            picture(&src.join(to).join(format!("img_{}_{made}.png", rng.below(9))), 40, 30, *made as u8);
            h.update(|r, cx| r.rescan(cx));
            format!("a file made in {to}")
        }
        4 | 5 => {
            let i = rng.below(1000);
            let gone = h.read(|r| {
                let files = &r.lib.entries;
                (files.len() > 4).then(|| files[i % files.len()].path.clone())
            });
            let Some(gone) = gone else { return "nothing to delete".into() };
            if rng.below(2) == 0 {
                let _ = std::fs::remove_file(&gone);
                h.update(|r, cx| r.rescan(cx));
                format!("deleted {}", gone.display())
            } else {
                let to = gone.with_file_name(format!("moved_{i}.{}", gone.extension().unwrap().to_string_lossy()));
                let _ = std::fs::rename(&gone, &to);
                h.update(|r, cx| r.rescan(cx));
                format!("renamed {} to {}", gone.display(), to.display())
            }
        }
        6 => {
            let scope = [
                Scope::All,
                Scope::Favorites,
                Scope::Rated,
                Scope::Continue,
                Scope::Folder(h.read(|r| r.lib.sources.first().map(|s| s.path.join("trip"))).unwrap_or_default()),
            ][rng.below(5)]
            .clone();
            h.update(|r, cx| {
                if r.screen == Screen::Browse {
                    r.set_scope(scope.clone(), cx);
                }
            });
            format!("{scope:?}")
        }
        7 => {
            let text = ["", "", "img", "-img", "trip 2", "png"][rng.below(6)];
            h.update(|r, cx| r.search.update(cx, |s, cx| s.set_text(text, cx)));
            format!("search {text:?}")
        }
        8 => {
            let (file, pane) = (rng.below(3), rng.below(3));
            let path = h._dir.0.join(format!("Downloads/dl_{file}.png"));
            h.update(|r, cx| r.dropped(std::slice::from_ref(&path), (pane < r.panes.len()).then_some(pane), cx));
            format!("dropped dl_{file} on {pane}")
        }
        9 => {
            let (pane, delta) = (rng.below(4), if rng.below(2) == 0 { 1.0 } else { -1.0 });
            let at = h.read(|r| {
                let (x, y, w, ph) = r.panes[pane % r.panes.len()].rect;
                point(px(x + w / 2.0), px(y + ph / 2.0 + r.titlebar_h))
            });
            h.cx.simulate_mouse_move(at, None, Modifiers::none());
            h.cx.simulate_event(gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Lines(point(0.0, delta)),
                modifiers: if rng.below(2) == 0 { Modifiers::control() } else { Modifiers::none() },
                ..Default::default()
            });
            h.settle();
            format!("wheel {delta} over {pane}")
        }
        10 => {
            let layout = [(true, false), (false, true), (false, true)][rng.below(3)];
            let layout = crate::book::Layout { spread: layout.0, vertical: layout.1, ..Default::default() };
            h.update(|r, cx| {
                if r.panes[r.focused].current().is_some() {
                    r.set_layout(r.focused, Some(layout), cx);
                }
            });
            format!("{layout:?}")
        }
        11 => {
            let n = [1, 1, 2, 4, 4][rng.below(5)];
            h.update(|r, cx| r.set_split(n, cx));
            format!("{n} panes")
        }
        12 => {
            h.keys("r r");
            "r r".into()
        }
        13 => {
            // A slide's time is up. A column glides on instead.
            h.update(|r, cx| {
                for ix in 0..r.panes.len() {
                    r.glide_strip(ix, cx);
                }
                for p in &mut r.panes {
                    p.shown_at = Instant::now() - Duration::from_secs(90);
                }
                r.tick(cx);
            });
            "a slide's time".into()
        }
        14 => {
            // Written over with another picture, or a book with fewer pages.
            let i = rng.below(1000);
            let file = h.read(|r| r.lib.entries.get(i % r.lib.entries.len().max(1)).map(|e| (e.path.clone(), e.kind)));
            let Some((path, kind)) = file else { return "nothing to write over".into() };
            *made += 1;
            match kind {
                Kind::Image if crate::exts::ext_lower(&path).is_some_and(|e| e == "png") => {
                    picture(&path, 30 + *made as u32 % 50, 40, *made as u8);
                }
                Kind::Book => comic(&path, std::iter::repeat_n(png(40, 60, *made as u8), 1 + *made % 4)),
                _ => return "not written over".into(),
            }
            h.update(|r, cx| r.rescan(cx));
            format!("wrote over {}", path.display())
        }
        15 | 16 => {
            // Another rosier on the library reads the folders first.
            let (db, sources) = h.read(|r| (r.db_path.clone(), r.lib.sources.clone()));
            *made += 1;
            picture(&src.join(format!("trip/other_{made}.png")), 25, 25, *made as u8);
            if let Ok(mut conn) = crate::db::open(&db) {
                for s in &sources {
                    let _ = crate::db::sync_source(&mut conn, s);
                }
            }
            h.update(|r, cx| r.rescan(cx));
            "another rosier first".into()
        }
        17 | 18 => {
            let i = rng.below(1000);
            h.update(|r, cx| {
                if !r.lib.entries.is_empty() {
                    r.toggle_favorite(i % r.lib.entries.len(), cx);
                }
            });
            format!("favorite {i}")
        }
        19 => {
            h.update(|r, cx| r.toggle_split_wide(cx));
            "split wide".into()
        }
        20 => {
            let page = rng.below(5);
            h.update(|r, cx| {
                if r.panes[r.focused].book.is_some() {
                    r.go_to_page(r.focused, page, cx);
                }
            });
            format!("page {page}")
        }
        21 => {
            let secs = [-30.0, -1.0, 0.5, 30.0][rng.below(4)];
            h.update(|r, _| r.seek_pane_by(r.focused, secs));
            format!("seek {secs}")
        }
        22 => {
            // A whole folder goes, or gets another name.
            let folder = src.join(["trip", "pngs", "new", "books", "clips"][rng.below(5)]);
            *made += 1;
            let what = if rng.below(3) == 0 {
                let _ = std::fs::remove_dir_all(&folder);
                "deleted"
            } else {
                let _ = std::fs::rename(&folder, src.join(format!("folder_{made}")));
                "renamed"
            };
            h.update(|r, cx| r.rescan(cx));
            format!("{what} {}", folder.display())
        }
        23 => {
            // Out of the library, and back in it.
            let gone = h.read(|r| r.lib.sources.first().map(|s| s.id));
            if let Some(id) = gone {
                h.update(|r, cx| r.remove_source(id, cx));
            }
            if rng.below(2) == 0 {
                h.settle();
            }
            h.update(|r, cx| r.folders_picked(vec![src.clone()], cx));
            h.settle();
            "the folder taken out and put back".into()
        }
        24 | 25 => {
            let (i, stars) = (rng.below(1000), rng.below(6) as u8);
            h.update(|r, cx| {
                if !r.lib.entries.is_empty() {
                    r.set_rating(i % r.lib.entries.len(), stars, cx);
                }
            });
            format!("{stars} stars for {i}")
        }
        26 | 27 => {
            let (pane, quarters) = (rng.below(4), 1 + rng.below(3) as u8);
            h.update(|r, cx| r.turn_picture(pane % r.panes.len(), quarters, cx));
            format!("{pane} turned {quarters}")
        }
        28 => {
            let i = rng.below(1000);
            h.update(|r, cx| {
                if !r.lib.entries.is_empty() {
                    r.toggle_hidden(i % r.lib.entries.len(), cx);
                }
            });
            format!("hide {i}")
        }
        29 => {
            let side = [120, 200, 320][rng.below(3)];
            h.update(|r, cx| r.set_thumb_side(side, cx));
            format!("tiles of {side}")
        }
        30 | 31 => {
            use crate::viewer::loupe::HeldBy;
            let pane = rng.below(4);
            let at = |r: &Rosier, part: f32| {
                let (x, y, w, ph) = r.panes[pane % r.panes.len()].rect;
                point(px(x + w * part), px(y + ph * part + r.titlebar_h))
            };
            h.update(|r, cx| {
                if r.screen == Screen::Split {
                    r.loupe_at(at(r, 0.5), HeldBy::Button, cx);
                }
            });
            if rng.below(2) == 0 {
                h.update(|r, cx| r.loupe_moved(at(r, 0.3), true, cx));
            }
            // Now and then something else is done with it still up.
            let kept_up = rng.below(3) == 0;
            if !kept_up {
                h.update(|r, cx| r.loupe_down(HeldBy::Button, cx));
            }
            format!("magnifier on {pane}{}", if kept_up { ", kept up" } else { "" })
        }
        32 => {
            h.update(|r, cx| r.cycle_play_order(r.focused, cx));
            "play order".into()
        }
        33 => {
            h.update(|r, cx| r.toggle_ab(r.focused, cx));
            "a-b".into()
        }
        34 => {
            h.update(|r, cx| r.cycle_sphere(r.focused, cx));
            "around".into()
        }
        35 | 36 => {
            // Locked, no key but the one that opens it does anything. A video
            // at its end may still go on to the next file.
            let on = |r: &Rosier| -> Vec<_> {
                let path = |p: &crate::pane::Pane| p.current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf);
                r.panes.iter().filter(|p| p.video.is_none()).map(|p| (path(p), p.page)).collect()
            };
            h.update(|r, cx| r.lock(cx));
            let (before, screen) = h.read(|r| (on(r), r.screen));
            let films = h.read(|r| r.panes.iter().filter(|p| p.video.is_some()).count());
            for _ in 0..rng.below(4) {
                h.keys(KEYS[rng.below(KEYS.len())]);
                h.update(|r, cx| r.tick(cx));
            }
            // A frame asked for just before the lock may still come, and pauses
            // the video again.
            let plays = |p: &crate::pane::Pane| p.video.as_ref().is_some_and(|v| !v.is_paused());
            let mut still = false;
            for _ in 0..200 {
                h.update(|r, cx| r.tick(cx));
                still = !h.read(|r| r.panes.iter().any(plays));
                if still {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(still, "a video plays on behind the lock");
            h.read(|r| {
                // The first screen has nothing to lock.
                assert!(r.locked.is_some() || r.screen == Screen::Onboarding, "a key opened the lock");
                assert_eq!(r.screen, screen, "a key got through the lock");
                if films == 0 {
                    assert_eq!(on(r), before, "a key got through the lock");
                }
            });
            h.keys("q");
            assert!(h.read(|r| r.locked.is_none()), "Q did not open the lock");
            "locked".into()
        }
        37 | 38 => {
            use crate::prefs::TileMotion::{All, Never, Pointed};
            let (what, n) = (rng.below(12), rng.below(3));
            h.update(|r, cx| {
                r.show_settings_page(crate::ui_settings::Page::ALL[rng.below(crate::ui_settings::Page::ALL.len())], cx);
                let s = &mut r.settings;
                match what {
                    0 => s.video_tiles = [All, Never, Pointed][n],
                    1 => s.book_tiles = [All, Never, Pointed][n],
                    2 => s.blur_thumbs = !s.blur_thumbs,
                    3 => s.blur_strength = [0, 50, 100][n],
                    4 => s.filmstrip = !s.filmstrip,
                    5 => s.filmstrip_size = [0, 50, 100][n],
                    6 => s.magnifier = [0, 50, 100][n],
                    7 => s.sharp_photos = !s.sharp_photos,
                    8 => s.sharp_books = !s.sharp_books,
                    9 => s.stack_bursts = !s.stack_bursts,
                    10 => s.lock_after = [0, 1, 30][n],
                    _ => s.wheel_zooms = !s.wheel_zooms,
                }
                cx.notify();
            });
            h.settle();
            h.keys("escape");
            format!("setting {what} {n}")
        }
        39 | 40 => {
            let (end, at) = (rng.below(2) == 0, rng.below(11) as f64 / 10.0);
            h.update(|r, cx| {
                r.drag_ab(r.focused, end, at, cx);
                r.ab_dropped(r.focused, cx);
            });
            format!("{} to {at}", if end { "B" } else { "A" })
        }
        _ => {
            let key = KEYS[rng.below(KEYS.len())];
            h.keys(key);
            key.into()
        }
    }
}

/// Moves the test's clock on, which stands still otherwise.
///
/// Pictures no longer shown wait five seconds before they are let go, so
/// without this every one a walk ever showed stays in memory (2 GB after 600
/// steps).
fn let_time_pass(h: &mut Harness) {
    h.cx.executor().advance_clock(std::time::Duration::from_secs(6));
    h.cx.run_until_parked();
}

fn walk(cx: &mut TestAppContext, seed: u64, steps: usize) {
    let dir = TempDir::new("random");
    let src = library(&dir.0);
    let page = std::fs::read(src.join("pngs/shot_0.png")).unwrap();
    comic(&src.join("books/one.cbz"), std::iter::repeat_n(page.clone(), 5));
    comic(&src.join("books/two.cbz"), std::iter::repeat_n(page, 3));
    std::fs::write(src.join("trip/moving.gif"), crate::anim::tests::gif(5, 40, 30, 4)).unwrap();
    if crate::mpv::can_load() {
        let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm");
        std::fs::create_dir_all(src.join("clips")).unwrap();
        std::fs::copy(&clip, src.join("clips/a.webm")).unwrap();
        std::fs::copy(&clip, src.join("trip/z.webm")).unwrap();
    }
    for i in 0..3u8 {
        picture(&dir.0.join(format!("Downloads/dl_{i}.png")), 20, 20, i);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let mut rng = Rng::of(seed);
    let mut log = Steps(seed, Vec::new());
    let mut made = 0;
    h.update(|r, cx| {
        r.hold_glides = true;
        r.set_split(4, cx);
        for ix in 0..4 {
            r.play_in_pane(ix, rng.below(r.lib.entries.len()), cx);
        }
    });
    for n in 1..=steps {
        let done = if rng.below(60) == 0 {
            h = h.restart(cx);
            h.update(|r, _| r.hold_glides = true);
            "restarted".into()
        } else {
            step(&mut h, &mut rng, &mut made)
        };
        log.1.push(done);
        if n % 20 == 0 {
            let_time_pass(&mut h);
        }
        if std::env::var_os("ROSIER_RANDOM_SHOW").is_some() {
            let state = h.read(|r| {
                let on: Vec<String> = r
                    .panes
                    .iter()
                    .map(|p| {
                        let kind = p.current().map(|i| format!("{:?}", r.lib.entries[i].kind));
                        let more = [
                            (p.book.is_some(), "book"),
                            (p.layout.is_some_and(|l| l.vertical), "column"),
                            (p.unshuffled.is_some(), "shuffled"),
                            (p.slideshow, "slides"),
                            (p.opened_private, "private"),
                            (p.video.is_some(), "playing"),
                            (p.error.is_some(), "error"),
                        ];
                        let more: Vec<&str> = more.into_iter().filter(|m| m.0).map(|m| m.1).collect();
                        let from = match &p.source {
                            Some(PaneSource::Favorites) => "favorites",
                            Some(PaneSource::Folder(_)) => "folder",
                            None => "nothing",
                        };
                        let list = if p.listed { "the library's list" } else { from };
                        format!("{}:{} of {} in {list}", kind.unwrap_or_default(), more.join("+"), p.items.len())
                    })
                    .collect();
                format!("{:?} sync={} aside={} {on:?}", r.screen, r.sync_settings, r.set_aside.len())
            });
            println!("{:28} {state}", log.1.last().unwrap());
        }
        h.read(check);
        if h.read(|r| r.screen == Screen::Onboarding) {
            break;
        }
    }
    log.1.push("4 at the end".into());
    h.update(|r, cx| r.set_split(4, cx));
    // A column shows pages, and no frame of its own while its top one cannot
    // be read.
    let waiting = |r: &Rosier| -> Vec<String> {
        let waits = |ix: usize, p: &crate::pane::Pane| {
            p.current().is_some() && !p.on_screen() && (p.strip.is_empty() || r.strip_at(ix).is_none())
        };
        let mut out = Vec::new();
        for (ix, p) in r.panes.iter().enumerate().filter(|(ix, p)| waits(*ix, p)) {
            let file = p.current().and_then(|i| r.lib.path(i)).map(|p| p.display().to_string());
            out.push(format!("pane {ix} on {file:?}, in a column: {}", r.strip_at(ix).is_some()));
        }
        out
    };
    let done = h.wait_for(|r| waiting(r).is_empty().then_some(())).is_some();
    assert!(done, "waits for its picture for good: {:?}", h.read(waiting));
    // Without a folder in the library nothing is read again, and a pane whose
    // last file is gone goes on saying so.
    let told = |r: &Rosier, p: &crate::pane::Pane| r.lib.sources.is_empty() && p.error.is_some();
    let left = |r: &Rosier| r.panes.iter().position(|p| p.source.is_some() && p.items.is_empty() && !told(r, p));
    let done = h.wait_for(|r| left(r).is_none().then_some(())).is_some();
    assert!(done, "pane {:?} has a source and no files for good", h.read(left));
    // The library lists what the database has.
    let conn = crate::db::open(&h.read(|r| r.db_path.clone())).unwrap();
    let kept: HashSet<PathBuf> = crate::db::visible_items(&conn).unwrap().into_iter().map(|e| e.path).collect();
    let here = |r: &Rosier| -> HashSet<PathBuf> {
        r.lib.entries.iter().filter(|e| crate::library::kept(e.id)).map(|e| e.path.clone()).collect()
    };
    if h.wait_for(|r| (here(r) == kept).then_some(())).is_none() {
        let now = h.read(here);
        panic!("only here: {:?}, only in the database: {:?}", &now - &kept, &kept - &now);
    }
    let saved: HashSet<i64> = crate::db::favorites(&conn).unwrap().into_iter().collect();
    // Files only looked at keep theirs until rosier quits.
    let marked = |r: &Rosier| r.lib.favorites.iter().copied().filter(|&id| crate::library::kept(id)).collect();
    if !h.read(|r| r.private) {
        assert_eq!(h.read::<HashSet<i64>>(marked), saved, "favorites");
        let mut stars = h.read(|r| r.lib.ratings.clone());
        stars.retain(|&id, n| crate::library::kept(id) && *n > 0);
        assert_eq!(stars, crate::db::ratings(&conn).unwrap(), "stars");
        let mut loops = h.read(|r| r.lib.loops.clone());
        loops.retain(|&id, _| crate::library::kept(id));
        assert_eq!(loops, crate::db::loops(&conn).unwrap(), "loops");
    }
    h.read(check);
    // Its pictures and videos go now, not with the last seed.
    h.cx.update(|window, _| window.remove_window());
    let_time_pass(&mut h);
}

#[gpui::test]
fn random_steps_leave_the_state_sound(cx: &mut TestAppContext) {
    // ROSIER_RANDOM_SEEDS=1000-1200 goes through others, and more of them.
    let seeds = std::env::var("ROSIER_RANDOM_SEEDS").ok().and_then(|s| {
        let (a, b) = s.split_once('-')?;
        Some(a.parse::<u64>().ok()?..b.parse::<u64>().ok()?)
    });
    // ROSIER_RANDOM_STEPS=1000 takes longer walks.
    let steps = std::env::var("ROSIER_RANDOM_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
    for seed in seeds.unwrap_or(1..4) {
        walk(cx, seed, steps);
    }
}
