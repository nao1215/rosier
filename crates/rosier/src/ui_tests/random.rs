//! Random steps through the real view, with keys, splits, private mode and
//! files that come and go.
//!
//! After each one the state must hold together, and at the end every pane must
//! show the file it is on.

use super::*;
use crate::entries::nr;
use crate::library::PaneSource;
use crate::queue::Rng;
use crate::session::Session;
use rosier_media::media::Kind;

const KEYS: [&str; 68] = [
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
    "shift-h",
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
    let files = r.base.lib.entries().len();
    assert!([1, 2, 4].contains(&r.viewer.panes.len()), "{} panes", r.viewer.panes.len());
    assert!(
        r.viewer.panes.focused() < r.viewer.panes.len(),
        "focus on pane {} of {}",
        r.viewer.panes.focused(),
        r.viewer.panes.len()
    );
    let mut places: Vec<usize> =
        r.viewer.panes.iter().map(|p| p.place).chain(r.viewer.panes.set_aside().keys().copied()).collect();
    places.sort_unstable();
    assert!(places.windows(2).all(|w| w[0] != w[1]), "one place twice: {places:?}");
    // Those lent to pictures of the board wait past 1000.
    assert!(places.iter().all(|&p| p < 4 || (1000..1004).contains(&p)), "{places:?}");
    for (ix, p) in r.viewer.panes.iter().enumerate() {
        assert!(p.items.iter().all(|&i| i < nr(files)), "pane {ix} lists a file past the library's");
        assert_eq!(p.items.iter().collect::<HashSet<_>>().len(), p.items.len(), "pane {ix} lists a file twice");
        assert!(p.items.is_empty() || p.pos < p.items.len(), "pane {ix} at {} of {}", p.pos, p.items.len());
        // Its last file found gone from disk, a pane says so and keeps its
        // source until the rescan that follows.
        let told = p.source.is_some() && p.notes.error.is_some();
        assert!(told || p.source.is_some() != p.items.is_empty(), "pane {ix} has a source or files, not both");
        // One no scan lists is there only when asked for.
        let asked = |f: &Path| p.given || p.asked.as_deref() == Some(f);
        let dotted =
            p.items.iter().filter_map(|&i| r.base.lib.path(i)).find(|f| rosier_media::media::dot_name(f) && !asked(f));
        assert!(dotted.is_none(), "pane {ix} lists {dotted:?}");
        assert!(p.screen.shown.is_none_or(|i| i < nr(files)), "pane {ix} shows a file past the library's");
        assert!(
            p.reading.book.as_ref().is_none_or(|b| Some(b.entry) == p.current()),
            "pane {ix} is in another file's book"
        );
        if p.source == Some(PaneSource::Favorites) {
            assert!(p.items.iter().all(|&i| r.base.lib.is_favorite(i)), "pane {ix} keeps a file that is no favorite");
        }
        if let Some(playing) = &p.play.reel {
            let now = p.current().map(|i| r.base.lib.entries()[i].id);
            assert_eq!(now, Some(playing.reel.scene().item), "pane {ix} is not in the video of its scene");
        }
        if let Some(order) = &p.unshuffled {
            let set = |v: &[EntryIx]| v.iter().copied().collect::<HashSet<_>>();
            assert_eq!(set(order), set(&p.items), "pane {ix}: two orders of the same files");
        }
    }
    if r.viewer.panes.sync_settings() && r.base.nav.in_player() {
        let mut set = r.viewer.panes.iter().filter(|p| p.source.is_some()).map(|p| p.shared_settings());
        if let Some(first) = set.next() {
            assert!(set.all(|s| s == first), "in sync, but the settings differ");
        }
    }
    for menu in [r.viewer.controls.menu().map(|m| m.0), r.viewer.controls.stars(), r.viewer.controls.volume()] {
        assert!(menu.is_none_or(|ix| ix < r.viewer.panes.len()), "the menu of a pane that went");
    }
    assert!(r.base.lib.loops().values().all(|(a, b)| 0.0 <= *a && a < b), "{:?}", r.base.lib.loops());
    // The keys go to the open list of tags, so it is one that shows.
    if let Some(crate::tagging::TagsOf::Pane(ix, path)) = &r.base.tagging.open {
        let now = r.viewer.panes.get(*ix).and_then(|p| p.current()).and_then(|i| r.base.lib.path(i));
        assert!(
            r.base.nav.in_player() && *ix == r.viewer.panes.focused(),
            "the tags of pane {ix}, with the keys on {}",
            r.viewer.panes.focused()
        );
        assert_eq!(now, Some(path.as_path()), "the tags of a file no longer in pane {ix}");
    }
    let gone = matches!(&r.browser.listing().scope, crate::library::Scope::Tag(Some(name)) if !r.base.lib.marks.tags().has(name));
    assert!(
        !gone || !r.base.ingest.is_loaded(),
        "the library lists a tag that is no more: {:?}",
        r.browser.listing().scope
    );
    assert!(r.browser.tiles.selected().is_none_or(|i| i < nr(files)), "a file past the library's is selected");
    assert!(r.browser.tiles.shown().iter().all(|&i| i < nr(files)), "the grid lists a file past the library's");
    // What is kept for the sidebar is what it would be now, or is known not to be. Each of
    // them stood still once when a file was hidden, tagged or written over elsewhere.
    if !r.browser.counts_are_old(r.base.record.revisions()) {
        assert_eq!(
            r.browser.scenes.lists(),
            crate::scene_lists::lists_of(
                &r.base.lib,
                r.base.settings.scenes,
                r.base.record.private(),
                r.browser.listing().kind
            ),
            "the scenes in the sidebar"
        );
        assert_eq!(
            r.base.tagging.counts,
            {
                let list = r.browser.listing();
                r.base.lib.count_tags(list.kind, list.orientation)
            },
            "the tags in the sidebar"
        );
        // Shapes that come in are listed together, twice a second.
        if r.base.ingest.sizes_left().is_none() {
            assert_eq!(
                r.browser.narrowed(),
                r.base.lib.narrowed(r.browser.listing().kind, r.browser.listing().orientation).as_ref(),
                "the counts of the filters"
            );
        }
    }
}

/// Something done with the user's tags.
fn tag_step(h: &mut Harness, rng: &mut Rng) -> String {
    use crate::library::Scope;
    use crate::tags::Change;
    let name = ["owl", "bear", "to print"][rng.below(3)];
    let (from, n) = (rng.below(1000), rng.below(4));
    match rng.below(8) {
        0..=3 => {
            let on = rng.below(4) > 0;
            h.update(|r, cx| {
                let tiles =
                    r.browser.tiles.shown().iter().skip(from % r.browser.tiles.shown().len().max(1)).take(n + 1);
                r.browser.picks_mut().files = tiles.filter_map(|&i| r.base.lib.path(i)).map(PathBuf::from).collect();
                r.browser.tag_chosen(
                    On::test(),
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &mut r.base.tagging,
                    &r.base.ingest,
                    name,
                    on,
                    cx,
                );
            });
            format!("{} {name} on {} tiles", if on { "put" } else { "took" }, n + 1)
        }
        4 => {
            let on = rng.below(2) == 0;
            h.update(|r, cx| {
                let chosen = r.browser.tiles.tiles_to_mark(&r.base.lib);
                r.marker().set_favorites(On::test(), &chosen, on, cx);
            });
            format!("the chosen are favorites: {on}")
        }
        5 => {
            h.update(|r, cx| r.marker().delete_tag(name, cx));
            format!("deleted the tag {name}")
        }
        6 => {
            let to = ["owl", "bear", "to print"][rng.below(3)];
            h.update(|r, cx| {
                if r.base.lib.marks.tags().has(name) && !r.base.lib.marks.tags().has(to) {
                    {
                        let marked = r.base.lib.change_tags(Change::Rename { from: name.into(), to: to.into() });
                        r.base.keep(marked);
                    }
                    r.marker().leave_gone_tag(cx);
                }
            });
            format!("the tag {name} is {to}")
        }
        _ => {
            let scope = Scope::Tag((n > 0).then(|| name.to_string()));
            h.update(|r, cx| {
                if !r.base.lib.marks.tags().is_empty() && (n == 0 || r.base.lib.marks.tags().has(name)) {
                    r.set_scope(scope.clone(), cx);
                }
            });
            format!("{scope:?}")
        }
    }
}

/// Sets a loop in one of the videos or takes it off, or opens a list of scenes.
fn scenes(h: &mut Harness, rng: &mut Rng) -> String {
    let (what, n) = (rng.below(3), rng.below(1000));
    h.update(|r, cx| {
        let videos: Vec<EntryIx> =
            r.base.lib.entries().numbers().filter(|&i| r.base.lib.entries()[i].kind == Kind::Video).collect();
        if what == 0 && !videos.is_empty() {
            let i = videos[n % videos.len()];
            let ab = (r.base.lib.loop_of(i).is_none() && crate::library::kept(r.base.lib.entries()[i].id))
                .then_some((0.2, 0.5));
            let marked = r.base.lib.set_loop(i, ab);
            r.base.keep(marked);
            return format!("the loop of {:?} is {ab:?}", r.base.lib.path(i));
        }
        r.set_settings(|s| s.scenes = crate::prefs::ScenesOf::Both, cx);
        if r.base.nav.in_library() {
            r.set_scope(crate::library::Scope::Scenes, cx);
        }
        let k = n % r.browser.scenes.lists().len().max(1);
        if what == 2 {
            r.open_scenes(k, cx);
        }
        format!("scenes {k} of {}, opened: {}", r.browser.scenes.lists().len(), what == 2)
    })
}

/// A picture as four by four means of its colors, whatever its size.
fn colors(px: &[u8], w: usize, h: usize) -> Vec<[u32; 3]> {
    let (cols, rows) = (w.min(4), h.min(4));
    let cell = |c: usize, r: usize| {
        let (xs, ys) = (c * w / cols..(c + 1) * w / cols, r * h / rows..(r + 1) * h / rows);
        let n = (xs.len() * ys.len()) as u32;
        let mut sum = [0u32; 3];
        for y in ys {
            for x in xs.clone() {
                (0..3).for_each(|k| sum[k] += u32::from(px[(y * w + x) * 4 + k]));
            }
        }
        sum.map(|s| s / n)
    };
    (0..rows).flat_map(|r| (0..cols).map(move |c| (c, r))).map(|(c, r)| cell(c, r)).collect()
}

/// Checks that each pane has the picture of the file it is on, and in a book
/// that of its page, or of both side by side. A column and a video are left out.
fn right_pictures(h: &mut Harness) {
    let ready = |r: &Rosier, ix: usize| {
        let p = &r.viewer.panes[ix];
        p.current().is_none() || p.on_screen() || p.reading.layout.is_some_and(|l| l.vertical)
    };
    let settled = |r: &Rosier| (0..r.viewer.panes.len()).all(|ix| ready(r, ix)) && !r.base.ingest.is_reading();
    if h.read(|r| !r.base.nav.in_player()) {
        return;
    }
    if h.wait_for(|r| settled(r).then_some(())).is_none() {
        let waits = h.read(|r| (0..r.viewer.panes.len()).filter(|&ix| !ready(r, ix)).collect::<Vec<_>>());
        panic!("panes {waits:?} go on loading, reading the library: {}", h.read(|r| r.base.ingest.is_reading()));
    }
    let shown = h.read(|r| {
        let one = |ix: usize| {
            let p = &r.viewer.panes[ix];
            let e = r.base.lib.entries().get(p.current()?)?;
            let whole =
                p.play.video.is_none() && p.notes.error.is_none() && p.around.mode.is_none() && !p.screen.partial;
            let plain = p.reading.layout.is_none_or(|l| !l.vertical) && p.screen.fade_from.is_none();
            let here = |e: &rosier_media::media::Entry| {
                std::fs::metadata(&e.path).is_ok_and(|m| {
                    rosier_media::media::entry(e.path.clone(), || Some(m)).is_some_and(|now| now.same_version(e))
                })
            };
            if !whole || !plain || !here(e) || (p.reading.book.is_none() && p.screen.shown != p.current()) {
                return None;
            }
            let (pages, rtl) = match (r.viewer.panes[ix].pages(&r.base.lib).view(), &p.reading.book) {
                (Some(view), _) => view,
                (None, Some(b)) => (vec![rosier_media::book::page_entry(e, b.pages().get(p.reading.page)?)], false),
                _ if e.kind == Kind::Image => (vec![e.clone()], false),
                _ => return None,
            };
            if p.reading.book.is_none() && !pages.iter().all(here) {
                return None;
            }
            let crop = r.viewer.books.crops(&r.base.lib, &r.viewer.panes[ix])
                && r.viewer.panes[ix].pages(&r.base.lib).view().is_some();
            Some((pages, rtl, crop, p.screen.frame_long, p.screen.frame.clone()?))
        };
        (0..r.viewer.panes.len()).map(one).collect::<Vec<_>>()
    });
    right_columns(h);
    for (ix, (pages, rtl, crop, long, frame)) in shown.into_iter().enumerate().filter_map(|(ix, s)| Some((ix, s?))) {
        let Ok(read) = crate::viewer::decode::decode_pages(&pages, rtl, long, crop) else { continue };
        let of = |frame: &gpui::RenderImage| {
            let size = frame.size(0);
            colors(frame.as_bytes(0).unwrap(), i32::from(size.width) as usize, i32::from(size.height) as usize)
        };
        let (want, now) = (of(&read.image), of(&frame));
        let names: Vec<_> = pages.iter().map(|e| e.path.display().to_string()).collect();
        let near = |(a, b): (&[u32; 3], &[u32; 3])| (0..3).all(|k| a[k].abs_diff(b[k]) < 24);
        let same = now.len() == want.len() && now.iter().zip(&want).all(near);
        if std::env::var_os("ROSIER_RANDOM_SHOW").is_some() {
            println!("compared {names:?}");
        }
        assert!(same, "pane {ix} shows another picture than {names:?}: {now:?}, not {want:?}");
    }
}

/// Checks that a column has every page it wants, each as its file is now.
fn right_columns(h: &mut Harness) {
    let lacks = |r: &Rosier, ix: usize| -> Vec<PathBuf> {
        let p = &r.viewer.panes[ix];
        let there = |path: &Path| {
            p.reading.column.pages.iter().any(|s| s.path == path) || p.reading.column.failed.contains_key(path)
        };
        let want = r
            .viewer
            .panes
            .pages(&r.base.lib, ix)
            .and_then(|p| p.column().wanted(&r.base.settings))
            .filter(|_| p.notes.error.is_none())
            .unwrap_or_default();
        want.into_iter().filter(|(e, _)| e.kind == Kind::Image && !there(&e.path)).map(|(e, _)| e.path).collect()
    };
    if h.wait_for(|r| (0..r.viewer.panes.len()).all(|ix| lacks(r, ix).is_empty()).then_some(())).is_none() {
        panic!("a column lacks {:?}", h.read(|r| (0..r.viewer.panes.len()).map(|ix| lacks(r, ix)).collect::<Vec<_>>()));
    }
    let pages = h.read(|r| {
        let mut pages = Vec::new();
        for ix in 0..r.viewer.panes.len() {
            for (e, _) in r
                .viewer
                .panes
                .pages(&r.base.lib, ix)
                .and_then(|p| p.column().wanted(&r.base.settings))
                .unwrap_or_default()
            {
                let file = r.viewer.panes[ix]
                    .current()
                    .and_then(|i| r.base.lib.entries().get(i))
                    .filter(|_| r.viewer.panes[ix].reading.book.is_some());
                let file = file.unwrap_or(&e);
                let now = rosier_media::media::entry(file.path.clone(), || std::fs::metadata(&file.path).ok());
                if now.is_some_and(|now| now.same_version(file))
                    && let Some(s) = r.viewer.panes[ix].reading.column.pages.iter().find(|s| s.path == e.path)
                {
                    pages.push((ix, e, s.long, s.image.clone()));
                }
            }
        }
        pages
    });
    for (ix, e, long, image) in pages {
        let Ok(d) = rosier_media::picture::decode_image(&e, long) else { continue };
        let want = colors(&d.image.pixels, d.image.width as usize, d.image.height as usize);
        let size = image.size(0);
        let now = colors(image.as_bytes(0).unwrap(), i32::from(size.width) as usize, i32::from(size.height) as usize);
        let near = |(a, b): (&[u32; 3], &[u32; 3])| (0..3).all(|k| a[k].abs_diff(b[k]) < 24);
        let same = now.len() == want.len() && now.iter().zip(&want).all(near);
        assert!(same, "the column of pane {ix} has another picture than {}: {now:?}, not {want:?}", e.path.display());
    }
}

/// What a walk did that later steps need to know.
#[derive(Default)]
struct Done {
    /// How many files and folders it made.
    made: usize,
    away: Vec<Away>,
    /// Private since the last start, or with one book in two panes. The page a
    /// book was turned to is not noted then, or is that of the other pane.
    pages_unsure: bool,
}

/// A file taken out of the library's folders for a while.
struct Away {
    was: PathBuf,
    kept_at: PathBuf,
    favorite: bool,
    stars: u8,
}

/// See `Done::pages_unsure`.
fn unsure(r: &Rosier) -> bool {
    let mut books =
        r.viewer.panes.iter().filter(|p| p.reading.book.is_some()).filter_map(|p| p.current()).collect::<Vec<_>>();
    let open = books.len();
    books.sort_unstable();
    books.dedup();
    r.base.record.private().on() || books.len() < open
}

/// What a pane shows, as the user sees it.
#[derive(Debug, PartialEq)]
struct Shown {
    file: PathBuf,
    /// The page of a book, left out for one read to its end, which starts over.
    page: Option<usize>,
    /// The files its pane goes through.
    list: Vec<PathBuf>,
    /// The one after it, for a video that plays and can end as rosier quits.
    next: Option<PathBuf>,
}

/// What must be the same after quitting and starting again.
#[derive(Debug, PartialEq)]
struct Kept {
    panes: usize,
    focused: usize,
    /// None for a pane whose file the next start need not show.
    shown: Vec<Option<Shown>>,
    side_by_side: bool,
    in_sync: bool,
    /// The library's view and the settings, with no pane.
    rest: Session,
}

fn stars_of(r: &Rosier, i: EntryIx) -> u8 {
    r.base.lib.entries().get(i).and_then(|e| r.base.lib.ratings().get(&e.id)).copied().unwrap_or(0)
}

/// What is kept of the library's view and the settings.
fn view_of(r: &Rosier) -> Session {
    let s = r.session();
    // A folder that went meanwhile is not gone back to.
    let scope = match s.scope {
        Scope::Folder(_) => Scope::All,
        scope => scope,
    };
    // Kept as whole numbers.
    let (tile_size, sidebar_w) = (s.tile_size.round(), s.sidebar_w.round());
    Session {
        scope,
        tile_size,
        sidebar_w,
        split: 1,
        split_side: false,
        in_player: false,
        board: None,
        // A test's window opens where the test has it, not maximized again.
        window: None,
        focused: 0,
        panes: Vec::new(),
        ..s
    }
}

/// The files pane `p` goes through, in its order.
fn listed(r: &Rosier, p: &crate::pane::Pane) -> Vec<PathBuf> {
    p.items.iter().filter_map(|&i| r.base.lib.path(i)).map(Path::to_path_buf).collect()
}

/// What the next start must show. None in private mode, which leaves the
/// session as it was before.
fn kept(r: &Rosier, pages: bool) -> Option<Kept> {
    // Without a folder in the library, rosier starts on the first screen.
    if r.base.record.private().on() || r.base.nav.onboarding() || r.base.lib.sources().is_empty() {
        return None;
    }
    let shown = |p: &crate::pane::Pane| {
        let i = p.current()?;
        let file = r.base.lib.path(i)?.to_path_buf();
        let comes = !p.opened_private
            && !r.base.record.private().in_private_source(&r.base.lib, &file)
            && !r.base.ingest.looking_at(&r.base.lib, p)
            && p.notes.error.is_none()
            && file.exists()
            && !r.base.lib.is_hidden(i);
        // The book opens where it was read last, which may be in another pane since this one
        // took note of its place.
        let read_on = p.reading.noted.page.is_some_and(|(at, ..)| {
            at == p.reading.book_at() && r.base.lib.resume_book_at(i).is_some_and(|last| last as usize != at as usize)
        });
        let page = p
            .reading
            .book
            .as_ref()
            .filter(|b| pages && !read_on && p.reading.page + 2 < b.len())
            .map(|_| p.reading.page);
        // Near its end a column of pictures starts at the one its last screen
        // begins with. A folder that was made one in another pane is one here too then.
        let folder = file.parent().and_then(|dir| r.base.lib.layouts().get(dir));
        let column =
            p.reading.book.is_none() && [p.reading.layout.as_ref(), folder].into_iter().flatten().any(|l| l.vertical);
        let list = listed(r, p);
        let plays = !p.play.paused && p.order != PlayOrder::RepeatOne && r.base.lib.entries()[i].kind == Kind::Video;
        let next = plays.then(|| list.iter().skip_while(|f| **f != file).nth(1).or(list.first()).cloned()).flatten();
        (comes && !column).then_some(Shown { file, page, list, next })
    };
    Some(Kept {
        panes: r.viewer.panes.len(),
        focused: r.viewer.panes.focused(),
        shown: r.viewer.panes.iter().map(shown).collect(),
        side_by_side: r.viewer.panes.split_side(),
        in_sync: r.viewer.panes.sync_settings(),
        rest: view_of(r),
    })
}

/// Whether pane `ix` is on a book with another one of its folder in the list.
fn in_a_series(r: &Rosier, ix: usize) -> bool {
    let p = &r.viewer.panes[ix];
    let folder = |i: EntryIx| r.base.lib.path(i).and_then(Path::parent);
    let book = |i: &EntryIx| r.base.lib.entries()[*i].kind == Kind::Book;
    p.current()
        .filter(book)
        .is_some_and(|on| p.items.iter().any(|&i| i != on && book(&i) && folder(nr(i.row())) == folder(nr(on.row()))))
}

/// Quits and starts again, and checks that what was on screen is back.
fn restart(mut h: Harness, cx: &mut TestAppContext, pages: bool) -> Harness {
    // A file deleted just before is found gone first.
    h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(()));
    // A paused video just sought past its end goes on to the next file, which mpv
    // tells a moment later.
    let films = |r: &Rosier| r.viewer.panes.iter().any(|p| p.play.paused && p.play.video.is_some());
    for _ in 0..20 {
        if !h.read(films) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        h.settle();
    }
    // Saved as the app does when it quits, and looked at in the same moment.
    let (looked, before) = h.update(|r, cx| {
        r.save_video_places();
        r.save_session();
        // Closed while pictures of the board have the panes, it starts with what Back
        // brings.
        r.back_from_board(cx);
        (r.viewer.panes.iter().any(|p| r.base.ingest.looking_at(&r.base.lib, p)), kept(r, pages))
    });
    let mut h = h.restart(cx);
    probe::hold_glides(true);
    // Nothing is saved before the library is read.
    h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.ingest.is_loaded()).then_some(()));
    let Some(before) = before else { return h };
    let browse = h.read(|r| r.base.nav.in_library());
    // A book opens with its pane, which waits in the library.
    if browse && before.shown.iter().flatten().any(|s| s.page.is_some()) {
        h.update(|r, cx| r.go_split(cx));
    }
    let same = |r: &Rosier| {
        let file =
            |ix: usize| r.viewer.panes.get(ix).and_then(|p| r.base.lib.path(p.current()?)).map(Path::to_path_buf);
        let page = |ix: usize| r.viewer.panes.get(ix).filter(|p| p.reading.book.is_some()).map(|p| p.reading.page);
        // Pictures side by side come back on the first of the two, or in the pair
        // next to that when a file new to the folder moved the pairs along.
        let beside = |ix: usize, s: &Shown| {
            let p = r
                .viewer
                .panes
                .get(ix)
                .filter(|p| p.reading.book.is_none() && p.reading.layout.is_some_and(|l| l.spread));
            p.is_some_and(|p| {
                let near =
                    p.items.iter().enumerate().filter(|(at, _)| (p.pos.saturating_sub(2)..p.pos + 4).contains(at));
                r.viewer.panes[ix]
                    .pages(&r.base.lib)
                    .view()
                    .is_some_and(|(two, _)| two.iter().any(|e| e.path == s.file))
                    || listed(r, p) != s.list && near.filter_map(|(_, &i)| r.base.lib.path(i)).any(|f| f == s.file)
            })
        };
        // A RAW file is under its JPEG then, if that came since it was opened.
        let its_jpeg = |ix: usize, raw: &Path| {
            let raw = r.base.lib.find(raw).filter(|_| r.base.settings.raw_with_jpeg);
            raw.and_then(|i| r.base.lib.jpeg_beside(i)).is_some_and(|jpeg| r.viewer.panes[ix].current() == Some(jpeg))
        };
        let shown = |(ix, s): (usize, &Option<Shown>)| {
            s.as_ref().is_none_or(|s| {
                (file(ix).as_ref() == Some(&s.file)
                    || s.next.is_some() && file(ix) == s.next
                    || beside(ix, s)
                    || its_jpeg(ix, &s.file))
                    && (s.page.is_none() || page(ix) == s.page)
            })
        };
        r.viewer.panes.len() == before.panes
            && (looked || r.viewer.panes.focused() == before.focused)
            && r.viewer.panes.sync_settings() == before.in_sync
            && view_of(r) == before.rest
            && (looked || r.viewer.panes.split_side() == before.side_by_side)
            && before.shown.iter().enumerate().all(shown)
    };
    if h.wait_for(|r| same(r).then_some(())).is_none() {
        let now = h.read(|r| kept(r, pages));
        let session = std::fs::read_to_string(h.read(|r| r.base.home.session()));
        panic!("started again it shows\n{now:#?}\nand before it was\n{before:#?}\n{session:?}");
    }
    h
}

/// One thing done with the board, which takes pictures from the library and the
/// panes, and lends the panes.
fn board_step(h: &mut Harness, rng: &mut Rng) -> String {
    let (pick, n) = (rng.below(4), rng.below(64));
    let what = match rng.below(14) {
        12 | 13 => {
            h.update(|r, cx| {
                r.boards.have_board(&r.base.record, &r.base.home);
                let ids: HashSet<u64> = r.boards.board().items().iter().map(|i| i.id).filter(|i| i % 3 == 0).collect();
                let by = [1, 3, rosier_media::turn::MIRROR, 0][pick];
                r.boards.change(
                    &mut r.base.ingest,
                    &r.base.record,
                    |b| if by > 0 { b.board_mut().turn(&ids, by) } else { b.board_mut().toggle_gray(&ids) },
                    cx,
                );
                r.boards.look_after_board(&r.base.record, &r.base.home, cx);
            });
            format!("part of the board turned ({pick})")
        }
        0 | 1 => {
            h.update(|r, cx| {
                if !r.base.nav.onboarding() && !r.base.lib.entries().is_empty() {
                    r.tile_to_board(On::test(), nr(n % r.base.lib.entries().len()), cx);
                }
            });
            format!("tile {n} to the board")
        }
        2 => {
            h.update(|r, cx| r.panes_to_board(On::test(), cx));
            "panes to the board".into()
        }
        3..=5 => {
            h.update(|r, cx| {
                r.boards.have_board(&r.base.record, &r.base.home);
                let all = r.boards.board().as_added();
                r.boards.pick(all.iter().skip(n % all.len().max(1)).take(pick + 1).copied().collect());
                r.board_to_panes(cx)
            });
            format!("{} of the board to the panes", pick + 1)
        }
        6 | 7 => {
            h.update(|r, cx| r.back_from_board(cx));
            "back from the board".into()
        }
        8 => {
            h.update(|r, cx| r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx));
            "new board".into()
        }
        9 => {
            h.update(|r, cx| {
                let other = r.boards.list().last().map(|b| b.id);
                other.into_iter().for_each(|id| {
                    r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, id, cx);
                });
            });
            "last board".into()
        }
        10 => {
            h.update(|r, cx| {
                if pick == 0 {
                    r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx);
                } else {
                    r.boards.bring_board_back(&mut r.base.ingest, &r.base.record, &mut r.base.undo, cx);
                }
            });
            format!("board deleted or brought back ({pick})")
        }
        _ => {
            h.update(|r, cx| {
                r.boards.change(
                    &mut r.base.ingest,
                    &r.base.record,
                    |b| if pick < 2 { b.board_mut().undo() } else { b.board_mut().tidy(None) },
                    cx,
                );
                r.boards.look_after_board(&r.base.record, &r.base.home, cx);
            });
            format!("board undone or tidied ({pick})")
        }
    };
    h.settle();
    h.read(|r| {
        let lent = r.viewer.panes.set_aside().keys().any(|k| *k >= 1000);
        assert!(!lent || r.boards.lent_panes().is_some(), "panes are lent and nobody gives them back");
        let ids: HashSet<u64> = r.boards.board().items().iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), r.boards.board().items().len());
        assert!(
            r.boards.private() == r.base.record.private().on() || !r.boards.shelf.is_loaded(),
            "the board of another mode"
        );
    });
    what
}

/// Takes a random step and returns what it was.
fn step(h: &mut Harness, rng: &mut Rng, done: &mut Done) -> String {
    if rng.below(12) == 0 {
        return board_step(h, rng);
    }
    let Done { made, away, .. } = done;
    let src = h._dir.0.join("Pictures");
    match rng.below(105) {
        96 | 97 => tag_step(h, rng),
        99 | 100 => {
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
                        r.viewer.panes.focused(),
                    )
                    .toggle_bookmark(cx);
            });
            "bookmark".into()
        }
        101 | 102 => {
            let page = rng.below(5);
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
                        r.viewer.panes.focused(),
                    )
                    .toggle_skip(page, cx);
            });
            format!("page {page} skipped or not")
        }
        103 | 104 => {
            let folder = src.join(["trip", "pngs", "new", "books", "trip/day2"][rng.below(5)]);
            let hidden = rng.below(3) == 0;
            h.update(|r, cx| r.browser.set_hidden(&mut r.base, folder.clone(), hidden, cx));
            format!("{} hidden: {hidden}", folder.display())
        }
        98 => {
            // What is written or open may be so as anything else happens.
            h.keys("t");
            format!("t, the tags open: {}", h.read(|r| r.base.tagging.open.is_some()))
        }
        78..=95 => {
            // Presses, on what is there to be pressed or anywhere.
            use gpui::{MouseButton, MouseDownEvent, MouseUpEvent};
            if h.read(|r| r.base.nav.onboarding()) {
                return "no presses on the first screen".into();
            }
            let window = h.cx.update(|window, _| window.viewport_size());
            let mut spot = || {
                let things = crate::ui::drawn();
                let part = |rng: &mut Rng| (1 + rng.below(98)) as f32 / 100.0;
                if things.is_empty() || rng.below(3) == 0 {
                    return (String::new(), point(window.width * part(rng), window.height * part(rng)));
                }
                let (name, b) = things[rng.below(things.len())].clone();
                (name, point(b.left() + b.size.width * part(rng), b.top() + b.size.height * part(rng)))
            };
            let ((name, at), (_, to)) = (spot(), spot());
            // Its buttons and a drag of it do what no test window can.
            if f32::from(at.y) < h.read(|r| r.base.window.titlebar_h()) {
                return "no presses on the title bar".into();
            }
            let (what, times) = (rng.below(8), 1 + rng.below(2));
            let button = if what == 0 { MouseButton::Right } else { MouseButton::Left };
            let modifiers = Modifiers::none();
            h.cx.simulate_mouse_move(at, None, modifiers);
            for click_count in 1..=times {
                h.cx.simulate_event(MouseDownEvent {
                    button,
                    position: at,
                    modifiers,
                    click_count,
                    first_mouse: false,
                });
                let end = if what == 1 { to } else { at };
                if what == 1 {
                    h.cx.simulate_mouse_move(to, button, modifiers);
                }
                h.cx.simulate_event(MouseUpEvent { button, position: end, modifiers, click_count });
            }
            h.settle();
            format!("{button:?} {times} times on {name:?} at {at:?}{}", if what == 1 { ", dragged" } else { "" })
        }
        0..=2 => {
            let (pane, i) = (rng.below(4), rng.below(1000));
            h.update(|r, cx| {
                if !r.base.lib.entries().is_empty() {
                    r.play_in_pane(pane % r.viewer.panes.len(), nr(i % r.base.lib.entries().len()), cx);
                }
            });
            format!("play {i} in {pane}")
        }
        3 => {
            *made += 1;
            let to = ["trip", "pngs", "new"][rng.below(3)];
            picture(&src.join(to).join(format!("img_{}_{made}.png", rng.below(9))), 40, 30, *made as u8);
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            format!("a file made in {to}")
        }
        4 | 5 => {
            let i = rng.below(1000);
            let gone = h.read(|r| {
                let files = &r.base.lib.entries();
                (files.len() > 4).then(|| files[nr(i % files.len())].path.clone())
            });
            let Some(gone) = gone else { return "nothing to delete".into() };
            if rng.below(2) == 0 {
                let _ = std::fs::remove_file(&gone);
                h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
                format!("deleted {}", gone.display())
            } else {
                let to = gone.with_file_name(format!("moved_{i}.{}", gone.extension().unwrap().to_string_lossy()));
                let _ = std::fs::rename(&gone, &to);
                h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
                format!("renamed {} to {}", gone.display(), to.display())
            }
        }
        6 => {
            if rng.below(3) == 0 {
                return scenes(h, rng);
            }
            let scope = [
                Scope::All,
                Scope::Favorites,
                Scope::Rated,
                Scope::Continue,
                Scope::Folder(
                    h.read(|r| r.base.lib.sources().first().map(|s| s.path.join("trip"))).unwrap_or_default(),
                ),
            ][rng.below(5)]
            .clone();
            h.update(|r, cx| {
                if r.base.nav.in_library() {
                    r.set_scope(scope.clone(), cx);
                }
            });
            format!("{scope:?}")
        }
        7 => {
            let text = ["", "", "img", "-img", "trip 2", "png"][rng.below(6)];
            h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text(text, cx)));
            format!("search {text:?}")
        }
        8 => {
            let (file, pane) = (rng.below(3), rng.below(3));
            let path = h._dir.0.join(format!("Downloads/dl_{file}.png"));
            // Several at once, one of the library with some from outside.
            if rng.below(3) == 0 {
                let own = rng.below(1000);
                let mut files: Vec<PathBuf> =
                    (0..=file).map(|k| h._dir.0.join(format!("Downloads/dl_{k}.png"))).collect();
                files.extend(any_file(h, own));
                h.update(|r, cx| {
                    r.viewer.dropped(
                        r.base.record.private(),
                        &mut r.base.input,
                        &mut r.base.ingest,
                        &files,
                        (pane < r.viewer.panes.len()).then_some(pane),
                        cx,
                    );
                });
                return format!("dropped {} files on {pane}", files.len());
            }
            h.update(|r, cx| {
                r.viewer.dropped(
                    r.base.record.private(),
                    &mut r.base.input,
                    &mut r.base.ingest,
                    std::slice::from_ref(&path),
                    (pane < r.viewer.panes.len()).then_some(pane),
                    cx,
                );
            });
            format!("dropped dl_{file} on {pane}")
        }
        53 | 54 => {
            // A camera's RAW file, its JPEG after it, and one of them gone.
            let raw = src.join(format!("trip/raw_{}.CR2", rng.below(3)));
            let jpeg = raw.with_extension("JPG");
            *made += 1;
            let what = match (raw.exists(), jpeg.exists()) {
                (false, _) => {
                    jpeg_picture(&raw, *made as u8);
                    "a RAW file"
                }
                (true, false) => {
                    jpeg_picture(&jpeg, *made as u8);
                    "its JPEG"
                }
                (true, true) => {
                    let _ = std::fs::remove_file([&jpeg, &jpeg, &raw][rng.below(3)]);
                    "one of the two deleted"
                }
            };
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            format!("{what}, {}", raw.display())
        }
        55 | 56 => {
            // From the grid, so that the pane goes through the library's list.
            let i = rng.below(1000);
            h.update(|r, cx| {
                r.screens().browse(None, cx);
                if let Some(&tile) = r.browser.tiles.shown().get(i % r.browser.tiles.shown().len().max(1)) {
                    r.open(tile, cx);
                }
            });
            format!("tile {i}")
        }
        57 | 58 => {
            // Outside the library, new or written over, and some hidden by a dot.
            let n = rng.below(4);
            let name = [".dot_0.png", ".dot_1.png", "dl_1.png", "dl_new.png"][n];
            let path = h._dir.0.join("Downloads").join(name);
            *made += 1;
            if n > 1 || !path.exists() {
                picture(&path, 20 + *made as u32 % 40, 30, *made as u8);
            }
            let pane = rng.below(5);
            h.update(|r, cx| {
                r.viewer.dropped(
                    r.base.record.private(),
                    &mut r.base.input,
                    &mut r.base.ingest,
                    std::slice::from_ref(&path),
                    (pane < r.viewer.panes.len()).then_some(pane),
                    cx,
                );
            });
            format!("dropped {name}, just made, on {pane}")
        }
        60 | 61 => {
            // From a folder opened in private mode alone, which leaves no trace. The folder
            // itself, now and then.
            let name = ["a.png", "b.png", ".dot.png", "c.cbz", "d.webm", ""][rng.below(6)];
            let file = h._dir.0.join("Hushed").join(name);
            if !file.exists() {
                return format!("no {name}");
            }
            if !h.read(|r| r.base.record.private().on()) {
                h.update(|r, cx| r.toggle_private(cx));
            }
            let pane = rng.below(5);
            h.update(|r, cx| {
                r.viewer.dropped(
                    r.base.record.private(),
                    &mut r.base.input,
                    &mut r.base.ingest,
                    std::slice::from_ref(&file),
                    (pane < r.viewer.panes.len()).then_some(pane),
                    cx,
                );
            });
            if rng.below(2) == 0 {
                h.settle();
            }
            let over = rng.below(2) == 0 && h.read(|r| r.base.record.private().on());
            if over {
                h.update(|r, cx| r.toggle_private(cx));
            }
            done.pages_unsure = true;
            format!("dropped {name} in private{}", if over { ", which ended" } else { "" })
        }
        59 => {
            // One of the library's own, hidden or not.
            let i = rng.below(1000);
            let Some(file) = any_file(h, i) else { return "nothing to drop".into() };
            h.update(|r, cx| {
                r.viewer.dropped(
                    r.base.record.private(),
                    &mut r.base.input,
                    &mut r.base.ingest,
                    std::slice::from_ref(&file),
                    None,
                    cx,
                );
            });
            format!("dropped {}", file.display())
        }
        9 => {
            let (pane, delta) = (rng.below(4), if rng.below(2) == 0 { 1.0 } else { -1.0 });
            let at = h.read(|r| {
                let (x, y, w, ph) = r.viewer.panes[pane % r.viewer.panes.len()].view.rect;
                point(px(x + w / 2.0), px(y + ph / 2.0 + r.base.window.titlebar_h()))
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
            let layout = rosier_media::book::Layout { spread: layout.0, vertical: layout.1, ..Default::default() };
            h.update(|r, cx| {
                if r.viewer.panes[r.viewer.panes.focused()].current().is_some() {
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
                            r.viewer.panes.focused(),
                        )
                        .set_layout(Some(layout), cx);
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
                for ix in 0..r.viewer.panes.len() {
                    r.viewer
                        .strip_of(
                            &mut r.base.lib,
                            &r.base.settings,
                            &mut r.base.record,
                            &r.base.nav,
                            &mut r.base.ingest,
                            &r.base.home,
                            &mut r.base.window,
                            &mut r.base.tagging,
                            ix,
                        )
                        .glide(cx);
                }
                for p in r.viewer.panes.iter_mut() {
                    p.state_mut().play.shown_at = Instant::now() - Duration::from_secs(90);
                }
                r.tick(cx);
            });
            "a slide's time".into()
        }
        14 => {
            // Written over with another picture, or a book with fewer pages.
            let i = rng.below(1000);
            let file = h.read(|r| {
                r.base.lib.entries().get(nr(i % r.base.lib.entries().len().max(1))).map(|e| (e.path.clone(), e.kind))
            });
            let Some((path, kind)) = file else { return "nothing to write over".into() };
            *made += 1;
            match kind {
                Kind::Image if rosier_media::exts::ext_lower(&path).is_some_and(|e| e == "png") => {
                    picture(&path, 30 + *made as u32 % 50, 40, *made as u8);
                }
                Kind::Book => comic(&path, (0..=*made % 4).map(|k| png(40, 60, (*made * 7 + k * 40) as u8))),
                _ => return "not written over".into(),
            }
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            format!("wrote over {}", path.display())
        }
        15 | 16 => {
            // Another rosier on the library reads the folders first.
            let (db, sources) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources().to_vec()));
            *made += 1;
            picture(&src.join(format!("trip/other_{made}.png")), 25, 25, *made as u8);
            if let Ok(mut conn) = crate::db::open(&db) {
                for s in &sources {
                    let _ = crate::db::sync_source(&mut conn, s);
                }
            }
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            "another rosier first".into()
        }
        17 | 18 => {
            let i = rng.below(1000);
            h.update(|r, cx| {
                if !r.base.lib.entries().is_empty() {
                    let i = nr(i % r.base.lib.entries().len());
                    r.marker().toggle_favorite(On::test(), i, cx);
                }
            });
            format!("favorite {i}")
        }
        62 | 63 => {
            // The margins of one book, or of all.
            let one = rng.below(2) == 0;
            h.update(|r, cx| {
                if one {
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
                            r.viewer.panes.focused(),
                        )
                        .crop(cx);
                } else {
                    r.viewer.toggle_crop(
                        &mut r.base.lib,
                        &r.base.settings,
                        &mut r.base.record,
                        &r.base.nav,
                        &mut r.base.ingest,
                        &r.base.home,
                        &mut r.base.window,
                        &mut r.base.tagging,
                        cx,
                    );
                }
            });
            format!("margins of {}", if one { "one" } else { "all" })
        }
        19 => {
            h.update(|r, cx| {
                r.viewer.toggle_split_wide(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    cx,
                );
            });
            "split wide".into()
        }
        20 => {
            let page = rng.below(5);
            h.update(|r, cx| {
                if r.base.nav.in_player() && r.viewer.panes[r.viewer.panes.focused()].reading.book.is_some() {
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
                            r.viewer.panes.focused(),
                        )
                        .go_to_page(page, cx);
                }
            });
            format!("page {page}")
        }
        21 => {
            let secs = [-30.0, -1.0, 0.5, 30.0][rng.below(4)];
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
                        r.viewer.panes.focused(),
                    )
                    .seek_by(secs);
            });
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
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            format!("{what} {}", folder.display())
        }
        23 => {
            // Out of the library, and back in it.
            let gone = h.read(|r| r.base.lib.sources().first().map(|s| s.id));
            if let Some(id) = gone {
                h.update(|r, cx| {
                    r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
                });
            }
            if rng.below(2) == 0 {
                h.settle();
            }
            h.update(|r, cx| r.folders_picked(vec![src.clone()], r.base.record.private().origin(), cx));
            h.settle();
            // Taken out, it forgets the marks of the files not there.
            away.clear();
            "the folder taken out and put back".into()
        }
        24 | 25 => {
            let (i, stars) = (rng.below(1000), rng.below(6) as u8);
            h.update(|r, cx| {
                if !r.base.lib.entries().is_empty() {
                    let i = nr(i % r.base.lib.entries().len());
                    r.browser.set_rating(On::test(), &mut r.base, i, stars, cx);
                }
            });
            format!("{stars} stars for {i}")
        }
        26 | 27 => {
            let (pane, quarters) = (rng.below(4), 1 + rng.below(3) as u8);
            h.update(|r, cx| {
                let ix = pane % r.viewer.panes.len();
                r.marker().turn(ix, quarters, cx);
            });
            format!("{pane} turned {quarters}")
        }
        28 => {
            let i = rng.below(1000);
            h.update(|r, cx| {
                // The eye that hides one or shows it again is on its tile.
                if let Some(&i) = r.browser.tiles.shown().get(i % r.browser.tiles.shown().len().max(1)) {
                    r.marker().toggle_hidden(i, cx);
                }
            });
            format!("hide {i}")
        }
        29 => {
            let side = [120, 200, 320][rng.below(3)];
            h.update(|r, _| r.base.pictures.set_side(side));
            format!("tiles of {side}")
        }
        30 | 31 => {
            use crate::viewer::loupe::HeldBy;
            let pane = rng.below(4);
            let at = |r: &Rosier, part: f32| {
                let (x, y, w, ph) = r.viewer.panes[pane % r.viewer.panes.len()].view.rect;
                point(px(x + w * part), px(y + ph * part + r.base.window.titlebar_h()))
            };
            h.update(|r, cx| {
                if r.base.nav.in_player() {
                    r.loupe_at(at(r, 0.5), HeldBy::Button, cx);
                }
            });
            if rng.below(2) == 0 {
                h.update(|r, cx| {
                    let to = at(r, 0.3);
                    r.viewer.magnifier.moved(
                        &r.viewer.panes,
                        &r.viewer.books,
                        &r.base.lib,
                        &r.base.settings,
                        &r.base.nav,
                        &r.base.window,
                        to,
                        true,
                        cx,
                    );
                });
            }
            // Now and then something else is done with it still up.
            let kept_up = rng.below(3) == 0;
            if !kept_up {
                h.update(|r, cx| r.viewer.magnifier.let_go(HeldBy::Button, cx));
            }
            format!("magnifier on {pane}{}", if kept_up { ", kept up" } else { "" })
        }
        32 => {
            h.update(|r, cx| {
                r.viewer
                    .stepper_of(
                        &mut r.base.lib,
                        &r.base.settings,
                        &mut r.base.record,
                        &r.base.nav,
                        &mut r.base.ingest,
                        &r.base.home,
                        &mut r.base.window,
                        &mut r.base.tagging,
                        r.viewer.panes.focused(),
                    )
                    .cycle_play_order(cx);
            });
            "play order".into()
        }
        33 => {
            h.update(|r, cx| {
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
                        r.viewer.panes.focused(),
                    )
                    .toggle_ab(cx);
            });
            "a-b".into()
        }
        34 => {
            h.update(|r, cx| {
                r.viewer
                    .sight_of(
                        &mut r.base.lib,
                        &r.base.settings,
                        &mut r.base.record,
                        &r.base.nav,
                        &mut r.base.ingest,
                        &r.base.home,
                        &mut r.base.window,
                        &mut r.base.tagging,
                        r.viewer.panes.focused(),
                    )
                    .cycle_sphere(cx);
            });
            "around".into()
        }
        35 | 36 => {
            // Locked, no key but the one that opens it does anything. A video
            // at its end may still go on to the next file.
            let on = |r: &Rosier| -> Vec<_> {
                let path = |p: &crate::pane::Pane| p.current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf);
                r.viewer.panes.iter().filter(|p| p.play.video.is_none()).map(|p| (path(p), p.reading.page)).collect()
            };
            h.update(|r, cx| r.lock(cx));
            let (before, screen) = h.read(|r| (on(r), r.base.nav.screen()));
            let films = h.read(|r| r.viewer.panes.iter().filter(|p| p.play.video.is_some()).count());
            for _ in 0..rng.below(4) {
                h.keys(KEYS[rng.below(KEYS.len())]);
                h.update(|r, cx| r.tick(cx));
            }
            // A frame asked for just before the lock may still come, and pauses
            // the video again.
            let plays = |p: &crate::pane::Pane| p.play.video.as_ref().is_some_and(|v| !v.is_paused());
            let mut still = false;
            for _ in 0..200 {
                h.update(|r, cx| r.tick(cx));
                still = !h.read(|r| r.viewer.panes.iter().any(plays));
                if still {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(still, "a video plays on behind the lock");
            h.read(|r| {
                // The first screen has nothing to lock.
                assert!(r.shell.lock.covers() || r.base.nav.onboarding(), "a key opened the lock");
                assert_eq!(r.base.nav.screen(), screen, "a key got through the lock");
                if films == 0 {
                    assert_eq!(on(r), before, "a key got through the lock");
                }
            });
            h.keys("q");
            assert!(h.read(|r| !r.shell.lock.covers()), "Q did not open the lock");
            "locked".into()
        }
        37 | 38 => {
            use crate::prefs::TileMotion::{All, Never, Pointed};
            let (what, n) = (rng.below(12), rng.below(3));
            h.update(|r, cx| {
                r.shell.show_settings_page(
                    &mut r.base.window,
                    &r.base.home,
                    crate::shell::settings::Page::ALL[rng.below(crate::shell::settings::Page::ALL.len())],
                    cx,
                );
                let s = &mut r.base.settings;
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
                        r.viewer.panes.focused(),
                    )
                    .drag_ab(end, at, cx);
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
                        r.viewer.panes.focused(),
                    )
                    .ab_dropped(cx);
            });
            format!("{} to {at}", if end { "B" } else { "A" })
        }
        41 | 42 => {
            // Taken out of its folder, to be put back later under its name.
            let i = rng.below(1000);
            let file = h.read(|r| {
                let n = r.base.lib.entries().len();
                let e = (n > 4).then(|| &r.base.lib.entries()[nr(i % n)]).filter(|e| crate::library::kept(e.id))?;
                (e.path.starts_with(&src) && e.path.is_file()).then(|| {
                    let at = i % n;
                    (e.path.clone(), r.base.lib.is_favorite(nr(at)), stars_of(r, nr(at)), r.base.record.private().on())
                })
            });
            let Some((was, favorite, stars, false)) = file else { return "nothing to take away".into() };
            *made += 1;
            let kept_at = h._dir.0.join(format!("away_{made}"));
            std::fs::rename(&was, &kept_at).unwrap();
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            let what = format!("took away {}", was.display());
            away.push(Away { was, kept_at, favorite, stars });
            what
        }
        43..=45 => {
            if away.is_empty() {
                return "nothing to put back".into();
            }
            let a = away.swap_remove(rng.below(away.len()));
            if a.was.exists() || !a.was.parent().is_some_and(Path::is_dir) {
                return "its place is gone".into();
            }
            std::fs::rename(&a.kept_at, &a.was).unwrap();
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            if h.read(|r| r.base.lib.excluded().iter().any(|dir| a.was.starts_with(dir))) {
                return "put back in a hidden folder".into();
            }
            let back = h.wait_for(|r| {
                r.base
                    .lib
                    .find(&a.was)
                    .filter(|_| !r.base.ingest.is_reading())
                    .map(|i| (r.base.lib.is_favorite(i), stars_of(r, nr(i.row()))))
            });
            if h.read(|r| !r.base.lib.sources().is_empty()) {
                assert_eq!(back, Some((a.favorite, a.stars)), "{} put back", a.was.display());
            }
            format!("put back {}", a.was.display())
        }
        46 | 47 => {
            let page = rng.below(8);
            h.update(|r, cx| {
                let own =
                    r.viewer.panes[r.viewer.panes.focused()].reading.book.as_ref().map_or(0, |b| b.own_pages().len());
                if page < own {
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
                            r.viewer.panes.focused(),
                        )
                        .toggle_skip(page, cx);
                }
            });
            format!("skip page {page}")
        }
        49..=52 => {
            // Some files on and as many back, at the speed of a held key or
            // slowly, ends where it started.
            let at = |r: &Rosier| {
                let p = &r.viewer.panes[r.viewer.panes.focused()];
                (p.current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf), p.reading.page)
            };
            // Two pictures of a folder side by side are one step, and which of
            // them the pane is on changes as their shapes become known.
            let fit = |r: &Rosier| {
                let p = &r.viewer.panes[r.viewer.panes.focused()];
                r.base.nav.in_player()
                    && !(p.reading.book.is_none() && p.reading.layout.is_some_and(|l| l.spread))
                    && !r.shell.settings_open()
                    && p.current().is_some()
                    && p.notes.error.is_none()
                    && !p.play.slideshow
                    && !r.viewer.panes.in_column(&r.base.lib, r.viewer.panes.focused())
            };
            // Found gone only as it is gone back to, if the library was not read since.
            let there = |r: &Rosier| {
                r.viewer.panes[r.viewer.panes.focused()].items.iter().all(|&i| r.base.lib.entries()[i].path.exists())
            };
            if !h.read(|r| fit(r) && there(r)) {
                return "no file to go on from".into();
            }
            // Shuffled, the list is put in an order of its own as the first folder read
            // as pages comes, and the way begins anew.
            let ordered = |r: &Rosier| r.viewer.panes[r.viewer.panes.focused()].unshuffled.is_some();
            let was_ordered = h.read(ordered);
            let (n, fast) = (1 + rng.below(5), rng.below(2) == 0);
            // A video at its end goes on by itself, so they all stand still.
            let hold = |h: &mut Harness| {
                h.update(|r, _| {
                    for p in r.viewer.panes.iter_mut() {
                        p.state_mut().play.paused = true;
                        if let Some(v) = &p.play.video {
                            v.set_paused(true);
                        }
                    }
                });
            };
            // A key pressed while a book is still being read goes past it.
            let wait = |h: &mut Harness, fast: bool| {
                let ix = h.read(|r| r.viewer.panes.focused());
                let book = |r: &Rosier| {
                    r.viewer.panes[ix].current().is_some_and(|i| r.base.lib.entries()[i].kind == Kind::Book)
                };
                if !fast || h.read(book) {
                    h.wait_for(|r| {
                        (r.viewer.panes[ix].on_screen() || r.viewer.panes.in_column(&r.base.lib, ix)).then_some(())
                    });
                }
            };
            hold(h);
            wait(h, false);
            let start = h.read(at);
            let mut went = 0;
            let mut way = vec![start.clone()];
            for _ in 0..n {
                let before = h.read(at);
                let of_a_series = h.read(|r| in_a_series(r, r.viewer.panes.focused()));
                h.update(|r, cx| {
                    r.viewer
                        .stepper_of(
                            &mut r.base.lib,
                            &r.base.settings,
                            &mut r.base.record,
                            &r.base.nav,
                            &mut r.base.ingest,
                            &r.base.home,
                            &mut r.base.window,
                            &mut r.base.tagging,
                            r.viewer.panes.focused(),
                        )
                        .by_hand(1, cx);
                });
                hold(h);
                wait(h, fast);
                if !h.read(fit) {
                    return "on to a file it does not go back from".into();
                }
                let now = h.read(at);
                if now == before {
                    break;
                }
                if h.read(ordered) != was_ordered {
                    return "on to a folder read as pages".into();
                }
                // Past either end of a volume comes the next or the one before,
                // whatever is listed between them.
                if now.0 != before.0 && (of_a_series || h.read(|r| in_a_series(r, r.viewer.panes.focused()))) {
                    return "on to a volume".into();
                }
                // One left half read opens there, with pages before it to go
                // back through.
                if now.0 != before.0 && now.1 > 0 {
                    return "on to a book read before".into();
                }
                went += 1;
                way.push(now);
            }
            way.push((None, 0));
            for _ in 0..went {
                h.update(|r, cx| {
                    r.viewer
                        .stepper_of(
                            &mut r.base.lib,
                            &r.base.settings,
                            &mut r.base.record,
                            &r.base.nav,
                            &mut r.base.ingest,
                            &r.base.home,
                            &mut r.base.window,
                            &mut r.base.tagging,
                            r.viewer.panes.focused(),
                        )
                        .by_hand(-1, cx);
                });
                hold(h);
                wait(h, fast);
                way.push(h.read(at));
            }
            let back = h.read(at);
            assert_eq!(back, start, "{went} on and as many back, fast: {fast}, {way:#?}");
            format!("{went} on and back")
        }
        48 => {
            let page = rng.below(8);
            h.update(|r, cx| {
                let there = r.viewer.panes[r.viewer.panes.focused()]
                    .reading
                    .book
                    .as_ref()
                    .is_some_and(|b| page < b.own_pages().len());
                if r.base.nav.in_player() && there {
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
                            r.viewer.panes.focused(),
                        )
                        .go_to_place(page, cx);
                }
            });
            format!("page {page} in the filmstrip")
        }
        _ => {
            let key = KEYS[rng.below(KEYS.len())];
            h.keys(key);
            key.into()
        }
    }
}

/// The `i`th file there is, not one of the folder opened in private mode alone.
fn any_file(h: &mut Harness, i: usize) -> Option<PathBuf> {
    let hushed = h._dir.0.join("Hushed").canonicalize().unwrap();
    let file = h.read(|r| r.base.lib.entries().get(nr(i % r.base.lib.entries().len().max(1))).map(|e| e.path.clone()));
    file.filter(|f| !f.starts_with(hushed))
}

/// A JPEG at `path`, also under a RAW file's name.
fn jpeg_picture(path: &Path, seed: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let img = image::RgbImage::from_pixel(48, 32, image::Rgb([seed.wrapping_mul(53), seed.wrapping_mul(91), 128]));
    img.save_with_format(path, image::ImageFormat::Jpeg).unwrap();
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

/// Checks that nothing kept on the disk is of the folder `dir`, or names it.
fn no_trace_of(kept: &TempDir, dir: &Path) {
    let drawn: Vec<PathBuf> =
        crate::thumb::KEPT.lock().unwrap().iter().filter(|p| p.starts_with(dir)).cloned().collect();
    assert!(drawn.is_empty(), "thumbnails of private files: {drawn:?}");
    let name = dir.file_name().unwrap().as_encoded_bytes();
    for file in std::fs::read_dir(kept.0.join("data")).unwrap().flatten() {
        let text = std::fs::read(file.path()).unwrap_or_default();
        assert!(!text.windows(name.len()).any(|w| w == name), "{} names {}", file.path().display(), dir.display());
    }
}

/// Checks that the grid lists what it would if it was listed anew now.
fn the_list_is_up_to_date(h: &mut Harness) {
    h.settle();
    if h.read(|r| r.base.ingest.is_reading() || !r.base.nav.in_library()) {
        return;
    }
    let names = |r: &Rosier| -> Vec<String> {
        r.browser.tiles.shown().iter().filter_map(|&i| r.base.lib.path(i)).map(|p| p.display().to_string()).collect()
    };
    let (before, after) = h.update(|r, _| {
        // The places reached are listed as they are saved, every few seconds.
        r.browser.save_watch(&mut r.base);
        let before = names(r);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        (before, names(r))
    });
    let what = h.read(|r| format!("{:?} by {:?}", r.browser.listing().scope, r.browser.listing().sort));
    let only = |a: &[String], b: &[String]| a.iter().filter(|x| !b.contains(x)).cloned().collect::<Vec<_>>();
    assert!(before == after, "{what}: gone {:?}, new {:?}", only(&before, &after), only(&after, &before));
}

/// Checks that what is known of each file of the library by its path or number is what the
/// database has.
fn same_by_file(h: &mut Harness, conn: &rusqlite::Connection) {
    let (hidden, turns) = (crate::db::hidden_items(conn).unwrap(), crate::db::turns(conn).unwrap());
    let (layouts, crops) = (crate::db::layouts(conn).unwrap(), crate::db::crops(conn).unwrap());
    let (bookmarks, shifts) = (crate::db::bookmarks(conn).unwrap(), crate::db::shifts(conn).unwrap());
    let mut excluded = crate::db::excluded_here(conn, &[]).unwrap();
    h.read(|r| {
        let lib = &r.base.lib;
        for (i, e) in lib.entries().iter().enumerate().filter(|(_, e)| crate::library::kept(e.id)) {
            let (i, path) = (nr(i), e.path.as_path());
            assert_eq!(lib.is_hidden(i), hidden.contains(&e.id), "hidden: {path:?}");
            assert_eq!(rosier_media::turn::of(path), turns.get(path).copied().unwrap_or(0), "turn of {path:?}");
            assert_eq!(lib.crop_of(i), crops.get(path).copied(), "margins of {path:?}");
            assert_eq!(lib.bookmarks_of(i), bookmarks.get(path), "bookmarks of {path:?}");
            assert_eq!(lib.shifts().get(path), shifts.get(path), "shifts of {path:?}");
            for of in [Some(path), path.parent()].into_iter().flatten() {
                let saved = layouts.get(of).map(|&bits| rosier_media::book::Layout::from_bits(bits));
                assert_eq!(lib.kept.layout_of(of), saved, "layout of {of:?}");
            }
        }
        let mut here = lib.excluded().to_vec();
        here.sort();
        excluded.sort();
        assert_eq!(here, excluded, "hidden folders");
    });
    // The board on screen, once what is owed of it is saved.
    if h.read(|r| r.boards.shelf.is_loaded() && r.boards.desk.id().is_some()) {
        assert!(h.wait_for(|r| (!r.boards.shelf.owes()).then_some(())).is_some(), "the board is not saved");
        let (id, items) = h.read(|r| (r.boards.desk.id().unwrap(), r.boards.board().items().to_vec()));
        let saved = crate::db::boards::load(conn, id).unwrap().expect("the board on screen is not kept");
        assert_eq!(items, saved.items().to_vec(), "the board");
    }
}

fn walk(cx: &mut TestAppContext, seed: u64, steps: usize) {
    let dir = TempDir::new("random");
    let src = library(&dir.0);
    let page = std::fs::read(src.join("pngs/shot_0.png")).unwrap();
    comic(&src.join("books/one.cbz"), (1..=4).map(|k| png(40, 60, k * 25)).chain([page.clone()]));
    comic(&src.join("books/two.cbz"), [page].into_iter().chain((1..=2).map(|k| png(40, 60, 255 - k * 25))));
    std::fs::write(src.join("trip/moving.gif"), rosier_media::anim::tests::gif(5, 40, 30, 4)).unwrap();
    // Every kind of file, one after the other.
    for i in [0u8, 3, 6, 9] {
        picture(&src.join(format!("mixed/{i}.png")), 50, 30 + u32::from(i), i);
    }
    std::fs::write(src.join("mixed/2.gif"), rosier_media::anim::tests::gif(3, 40, 30, 4)).unwrap();
    comic(&src.join("mixed/5.cbz"), (0..4).map(|k| png(40, 60, k)));
    if rosier_media::mpv::can_load() {
        let clip = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
        std::fs::create_dir_all(src.join("clips")).unwrap();
        std::fs::copy(&clip, src.join("clips/a.webm")).unwrap();
        std::fs::copy(&clip, src.join("trip/z.webm")).unwrap();
        for i in [1, 4, 7] {
            std::fs::copy(&clip, src.join(format!("mixed/{i}.webm"))).unwrap();
        }
    }
    for i in 0..3u8 {
        picture(&dir.0.join(format!("Downloads/dl_{i}.png")), 20, 20, i);
    }
    // Pages with white margins, of different widths.
    let framed = |edge: u32| {
        let page = image::RgbImage::from_fn(60, 90, |x, y| {
            let inside = (edge..60 - edge).contains(&x) && (edge..90 - edge).contains(&y);
            image::Rgb(if inside { [40, 90, 160] } else { [255; 3] })
        });
        let mut png = std::io::Cursor::new(Vec::new());
        page.write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.into_inner()
    };
    comic(&src.join("books/three.cbz"), [8, 14, 20, 11].map(framed).into_iter());
    let hushed = dir.0.join("Hushed");
    for (k, name) in ["a.png", "b.png", ".dot.png"].iter().enumerate() {
        picture(&hushed.join(name), 30, 20, k as u8 * 60);
    }
    comic(&hushed.join("c.cbz"), (0..4).map(|k| png(40, 60, k * 50)));
    if rosier_media::mpv::can_load() {
        let clip = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
        std::fs::copy(&clip, hushed.join("d.webm")).unwrap();
    }
    // As rosier keeps it (/private/var on macOS).
    let hushed = hushed.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let mut rng = Rng::of(seed);
    let mut log = Steps(seed, Vec::new());
    let mut past = Done::default();
    h.update(|r, cx| {
        probe::hold_glides(true);
        r.set_split(4, cx);
        for ix in 0..4 {
            r.play_in_pane(ix, nr(rng.below(r.base.lib.entries().len())), cx);
        }
    });
    for n in 1..=steps {
        let done = if rng.below(25) == 0 {
            h = restart(h, cx, !past.pages_unsure);
            past.pages_unsure = h.read(unsure);
            "restarted".into()
        } else {
            step(&mut h, &mut rng, &mut past)
        };
        log.1.push(done);
        if n % 20 == 0 {
            let_time_pass(&mut h);
        }
        if std::env::var_os("ROSIER_RANDOM_SHOW").is_some() {
            let state = h.read(|r| {
                let on: Vec<String> = r
                    .viewer
                    .panes
                    .iter()
                    .map(|p| {
                        let kind = p.current().map(|i| format!("{:?}", r.base.lib.entries()[i].kind));
                        let more = [
                            (p.reading.book.is_some(), "book"),
                            (p.reading.layout.is_some_and(|l| l.vertical), "column"),
                            (p.unshuffled.is_some(), "shuffled"),
                            (p.play.slideshow, "slides"),
                            (p.opened_private, "private"),
                            (p.play.video.is_some(), "playing"),
                            (p.notes.error.is_some(), "error"),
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
                format!(
                    "{:?} sync={} aside={} {on:?}",
                    r.base.nav.screen(),
                    r.viewer.panes.sync_settings(),
                    r.viewer.panes.set_aside().len()
                )
            });
            println!("{:28} {state}", log.1.last().unwrap());
        }
        past.pages_unsure |= h.read(unsure);
        h.read(check);
        if n % 5 == 0 {
            right_pictures(&mut h);
        }
        the_list_is_up_to_date(&mut h);
        if h.read(|r| r.base.nav.onboarding()) {
            break;
        }
    }
    log.1.push("4 at the end".into());
    h.update(|r, cx| r.set_split(4, cx));
    // A column shows pages, and no frame of its own while its top one cannot
    // be read.
    let waiting = |r: &Rosier| -> Vec<String> {
        let waits = |ix: usize, p: &crate::pane::Pane| {
            p.current().is_some()
                && !p.on_screen()
                && (p.reading.column.pages.is_empty() || !r.viewer.panes.in_column(&r.base.lib, ix))
        };
        let mut out = Vec::new();
        for (ix, p) in r.viewer.panes.iter().enumerate().filter(|(ix, p)| waits(*ix, p)) {
            let file = p.current().and_then(|i| r.base.lib.path(i)).map(|p| p.display().to_string());
            out.push(format!("pane {ix} on {file:?}, in a column: {}", r.viewer.panes.in_column(&r.base.lib, ix)));
        }
        out
    };
    let done = h.wait_for(|r| waiting(r).is_empty().then_some(())).is_some();
    assert!(done, "waits for its picture for good: {:?}", h.read(waiting));
    // Without a folder in the library nothing is read again, and a pane whose
    // last file is gone goes on saying so.
    let told = |r: &Rosier, p: &crate::pane::Pane| r.base.lib.sources().is_empty() && p.notes.error.is_some();
    let left = |r: &Rosier| r.viewer.panes.iter().position(|p| p.source.is_some() && p.items.is_empty() && !told(r, p));
    let done = h.wait_for(|r| left(r).is_none().then_some(())).is_some();
    assert!(done, "pane {:?} has a source and no files for good", h.read(left));
    // The library lists what the database has.
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let kept: HashSet<PathBuf> = crate::db::visible_items(&conn).unwrap().into_iter().map(|e| e.path).collect();
    let here = |r: &Rosier| -> HashSet<PathBuf> {
        r.base.lib.entries().iter().filter(|e| crate::library::kept(e.id)).map(|e| e.path.clone()).collect()
    };
    if h.wait_for(|r| (here(r) == kept).then_some(())).is_none() {
        let now = h.read(here);
        panic!("only here: {:?}, only in the database: {:?}", &now - &kept, &kept - &now);
    }
    let saved: HashSet<i64> = crate::db::favorites(&conn).unwrap().into_iter().collect();
    // Files only looked at keep theirs until rosier quits.
    let marked = |r: &Rosier| r.base.lib.favorites().iter().copied().filter(|&id| crate::library::kept(id)).collect();
    if !h.read(|r| r.base.record.private().on()) {
        assert_eq!(h.read::<HashSet<i64>>(marked), saved, "favorites");
        let mut stars = h.read(|r| r.base.lib.ratings().clone());
        stars.retain(|&id, n| crate::library::kept(id) && *n > 0);
        assert_eq!(stars, crate::db::ratings(&conn).unwrap(), "stars");
        let mut tags: std::collections::HashMap<String, HashSet<i64>> = h.read(|r| {
            r.base
                .lib
                .marks
                .tags()
                .names()
                .into_iter()
                .map(|n| (n.clone(), r.base.lib.marks.tags().files(Some(&n))))
                .collect()
        });
        tags.values_mut().for_each(|files| files.retain(|&id| crate::library::kept(id)));
        assert_eq!(tags, crate::db::tags(&conn).unwrap(), "tags");
        let mut loops = h.read(|r| r.base.lib.loops().clone());
        loops.retain(|&id, _| crate::library::kept(id));
        assert_eq!(loops, crate::db::loops(&conn).unwrap(), "loops");
        same_by_file(&mut h, &conn);
    }
    h.read(check);
    // Its pictures and videos go now, not with the last seed.
    let_time_pass(&mut h);
    let dir = h.close();
    no_trace_of(&dir, &hushed);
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
