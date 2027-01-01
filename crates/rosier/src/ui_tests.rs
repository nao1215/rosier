//! Drives the real view in gpui's test harness. It opens a library of generated
//! pictures on disk, sends keys and clicks in, and checks state and drawn
//! frames.

use crate::app::marks;
use crate::entries::{EntryIx, nr};
use crate::features::On;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{Entity, ListOffset, Modifiers, TestAppContext, VisualTestContext, point, px};

use crate::app::{PaneMenu, Rosier};
use crate::library::{KindFilter, Scope, SortBy, Subfolders};
use crate::navigation::Screen;
use crate::pane::Step;
use crate::prefs::PlayOrder;
use crate::probe::{self, Count};
use crate::viewer::test_jobs as job;
use rosier_media::mpv::TrackKind;
use rosier_media::test_dir::TempDir;

mod aside;
mod board;
mod board_back;
mod board_collect;
mod board_list;
mod board_rough;
mod book_strip;
mod books;
mod canary;
#[cfg(target_os = "linux")]
mod change_table;
mod comic_info;
mod crisp;
mod filmstrip;
mod filter;
mod follows;
mod grid;
mod held;
mod hide_key;
mod home;
#[cfg(target_os = "linux")]
mod key_table;
mod lock;
mod meanwhile;
mod menus;
mod models;
mod moving_tiles;
mod opening;
mod own_lists;
mod panes;
mod pointer;
mod presses;
mod private;
mod prompts;
mod random;
mod recent;
mod rescan;
mod saved;
mod scenes;
mod screens;
mod session;
mod settings;
mod several;
mod sidebar;
mod sittings;
mod stacks;
mod to_and_fro;
mod turned_off;
mod video;
mod viewer;

/// Writes a small gradient picture. The extension picks the format.
fn picture(path: &Path, w: u32, h: u32, seed: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 255 / w) as u8 ^ seed, (y * 255 / h) as u8, seed.wrapping_mul(37)])
    });
    img.save(path).unwrap();
}

/// A gray PNG picture, `w` by `h`.
fn png(w: u32, h: u32, gray: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbImage::from_pixel(w, h, image::Rgb([gray; 3]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// Writes a comic at `path` with `pages` named 01.png, 02.png and so on.
fn comic(path: &Path, pages: impl Iterator<Item = Vec<u8>>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let pages: Vec<(String, Vec<u8>)> = pages.enumerate().map(|(k, d)| (format!("{:02}.png", k + 1), d)).collect();
    let files: Vec<(&str, &[u8])> = pages.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    rosier_media::book::tests::zip_of(path, &files);
}

/// Makes a library folder with JPEGs in `trip/`, one in `trip/day2/`, PNGs in
/// `pngs/`, and an unreadable file at the top.
fn library(root: &Path) -> PathBuf {
    let src = root.join("Pictures");
    let written = std::time::SystemTime::now();
    for i in 0..6u8 {
        picture(&src.join(format!("trip/img_{i}.jpg")), 64 + 8 * u32::from(i), 48, i * 40);
    }
    picture(&src.join("trip/day2/late.jpg"), 40, 80, 9);
    for i in 0..3u8 {
        picture(&src.join(format!("pngs/shot_{i}.png")), 32, 32, i * 70);
    }
    std::fs::write(src.join("broken.jpg"), b"not a picture").unwrap();
    // All from one moment, as they were written across a second on a slow run, and the
    // first then sorted apart by date.
    same_time(&src, written);
    src
}

/// Gives every file under `dir` the modification time `at`.
fn same_time(dir: &Path, at: std::time::SystemTime) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            same_time(&path, at);
        } else {
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        }
    }
}

/// The modifier rosier's shortcuts take (`keys::shortcut`), Command on macOS
/// and Control elsewhere.
fn shortcut_mods() -> Modifiers {
    if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() }
}

/// Whether `at` is on the button that goes to the board, for those that press their way
/// along the viewer's top bar.
fn to_board(at: gpui::Point<gpui::Pixels>) -> bool {
    crate::ui::drawn_bounds("top-board").is_some_and(|b| b.contains(&at))
}

struct Harness {
    view: Entity<Rosier>,
    cx: VisualTestContext,
    _dir: TempDir,
}

impl Rosier {
    /// Plays entry `i` in pane `ix`, as if it was chosen in the library.
    fn play_in_pane(&mut self, ix: usize, i: EntryIx, cx: &mut gpui::Context<Self>) {
        self.play(ix, crate::viewer::Asked::File(i), cx);
    }

    /// Whether the database or the folders are being read.
    fn is_reading(&self) -> bool {
        self.ingest.is_reading(self.record.reads_library())
    }

    fn side_of(&self) -> crate::browser::SideOf<'_> {
        crate::browser::SideOf::new(&self.lib, &self.settings, &self.tagging, &self.boards, self.record.private())
    }

    fn side_rows(&self) -> Vec<crate::browser::SideRow> {
        self.browser.side_rows(self.side_of())
    }

    fn side_lists(&self) -> Vec<(crate::library::Scope, &'static str, crate::assets::Icon, &'static str, usize)> {
        self.browser.side_lists(self.side_of())
    }

    fn toggle_side_focus(&mut self) {
        let of =
            crate::browser::SideOf::new(&self.lib, &self.settings, &self.tagging, &self.boards, self.record.private());
        self.browser.toggle_side_focus(of);
    }

    /// Whether what tile `i` stands for is on the board.
    fn tile_on_board(&self, i: EntryIx) -> bool {
        self.boards.holds_all(&self.browser.tiles.sources_of(&self.lib, i))
    }

    /// Whether a menu that has the keys is open.
    fn menu_open(&self) -> bool {
        crate::app::menu_open(&self.viewer, &self.settings, &self.shell, &self.tagging, &self.browser)
    }

    /// What files and folders are called on the screen now.
    fn names(&self) -> crate::names::Names<'_> {
        crate::names::Names { lib: &self.lib, settings: &self.settings }
    }
}

impl Harness {
    /// Opens rosier on a fresh database. With `folder`, the library starts with
    /// it. Without, onboarding shows.
    fn open(cx: &mut TestAppContext, folder: bool) -> Self {
        let dir = TempDir::new("app");
        let initial = if folder { vec![library(&dir.0)] } else { Vec::new() };
        Self::open_in(cx, dir, initial)
    }

    /// Quits and starts rosier again on the same database.
    fn restart(self, cx: &mut TestAppContext) -> Self {
        let dir = self.close();
        Self::open_in(cx, dir, Vec::new())
    }

    /// Quits, and returns the folder with the database.
    fn close(self) -> TempDir {
        let Harness { cx: mut old, _dir: dir, view } = self;
        // Quitting ends the process, and picture in picture with it. Left open, its
        // window kept this rosier, which went on saving beside the next.
        if let Some(pip) = view.update(&mut old, |r, _| r.viewer.pip.take()) {
            let _ = pip.update(&mut old, |_, window, _| window.remove_window());
        }
        if let Some(board) = view.update(&mut old, |r, cx| r.boards.ends(&mut r.ingest, &r.record, &mut r.undo, cx)) {
            let _ = board.update(&mut old, |_, window, _| window.remove_window());
        }
        drop(view);
        old.update(|window, _| window.remove_window());
        // What the closing window gave to be saved is written first, as
        // quitting waits for it.
        old.run_until_parked();
        // Pictures wait for a frame or a timer to be let go of. No frame comes any more, and
        // the clock of the tests stands still, so each rosier closed left its own behind.
        old.executor().advance_clock(Duration::from_secs(5));
        old.run_until_parked();
        dir
    }

    fn open_in(cx: &mut TestAppContext, dir: TempDir, initial: Vec<PathBuf>) -> Self {
        let mut h = Self::begin_in(cx, dir, initial);
        h.settle();
        h
    }

    /// `open_in` without the wait for what it reads.
    fn begin_in(cx: &mut TestAppContext, dir: TempDir, initial: Vec<PathBuf>) -> Self {
        // rosier's own threads schedule gpui work, which the test scheduler otherwise flags.
        cx.executor().allow_parking();
        let db_path = dir.0.join("data/rosier.db");
        if !db_path.exists() {
            crate::db::initialize(&db_path).unwrap();
        }
        let window = cx.add_window(|_, cx| {
            let mut r = Rosier::new(db_path, initial, None, cx);
            if r.window.registers_app() {
                r.window.toggle_registering();
            }
            r
        });
        let view = window.root(cx).unwrap();
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            let focus = view.read(cx).window.focus().clone();
            window.focus(&focus, cx);
        });
        Harness { view, cx: vcx, _dir: dir }
    }

    /// Runs pending work, waits for thumbnail and decode threads, and draws.
    fn settle(&mut self) {
        for _ in 0..50 {
            self.cx.run_until_parked();
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
            let busy = self.read(|r| r.is_reading() || r.pictures.grid().pending > 0);
            if !busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Fails when a frame that nothing asked for shows something new after `input`. Users would
    /// see it only with their next key or move of the pointer.
    ///
    /// gpui does not listen to a `notify` or a `focus` while it draws. Those have to come once the
    /// frame is done.
    fn said_all(&mut self, input: &str) {
        for _ in 0..10 {
            self.cx.run_until_parked();
            // What another window draws, as that of the board or of a rosier opened before, is
            // noted in the same place.
            if self.cx.windows().len() > 1 {
                return;
            }
            // The row of the recently opened slides with the time.
            let drawn = || {
                let all = crate::ui::drawn().into_iter().chain(crate::ui::floating());
                all.filter(|(name, _)| !name.starts_with("recent-")).collect::<Vec<_>>()
            };
            // What came in meanwhile says so itself.
            let came = std::rc::Rc::new(std::cell::Cell::new(false));
            let said = came.clone();
            let _listens = self.cx.update(|_, cx| cx.observe(&self.view, move |_, _| said.set(true)));
            let asked = drawn();
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
            let now = drawn();
            if came.get() {
                continue;
            }
            let new = |a: &[(String, _)], b: &[(String, _)]| a.iter().find(|x| !b.contains(x)).cloned();
            assert_eq!((new(&asked, &now), new(&now, &asked)), (None, None), "drawn before and after {input}");
            return;
        }
    }

    /// Settles until `f` gives something, for up to 30 s. Background work
    /// (rescans, video lengths, full-size decodes) takes several times longer
    /// on a 4-core CI runner under coverage than here.
    fn wait_for<T>(&mut self, mut f: impl FnMut(&Rosier) -> Option<T>) -> Option<T> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.settle();
            if let Some(v) = self.read(&mut f) {
                return Some(v);
            }
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn read<T>(&mut self, f: impl FnOnce(&Rosier) -> T) -> T {
        self.cx.update(|_, cx| f(self.view.read(cx)))
    }

    fn update<T>(&mut self, f: impl FnOnce(&mut Rosier, &mut gpui::Context<Rosier>) -> T) -> T {
        let out = self.cx.update(|_, cx| self.view.update(cx, f));
        self.settle();
        out
    }

    /// Moves the pointer to the middle of what is drawn as `name`, and clicks there.
    fn click(&mut self, name: &str) {
        self.settle();
        let at = crate::ui::drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).center();
        self.cx.simulate_mouse_move(at, None, Modifiers::none());
        self.cx.simulate_click(at, Modifiers::none());
        self.said_all(name);
        self.settle();
    }

    /// Types `keys`. The tests write shortcuts with ctrl, which is Command on
    /// macOS (`keys::shortcut`).
    fn keys(&mut self, keys: &str) {
        let keys = if cfg!(target_os = "macos") { keys.replace("ctrl-", "cmd-") } else { keys.to_string() };
        for key in keys.split(' ') {
            self.cx.simulate_keystrokes(key);
            // The next key has the window drawn again, which would hide what this one missed.
            self.said_all(key);
        }
        self.settle();
    }

    fn name(&mut self, i: Option<EntryIx>) -> String {
        self.read(|r| {
            i.and_then(|i| r.lib.path(i)).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
    }

    fn selected_name(&mut self) -> String {
        let i = self.read(|r| r.browser.tiles.selected());
        self.name(i)
    }

    /// Waits until pane `ix` shows a decoded frame (or gives up).
    fn wait_frame(&mut self, ix: usize) -> bool {
        self.wait_for(|r| r.viewer.panes[ix].screen.frame.is_some().then_some(())).is_some()
    }
}

/// The folders and files the library database holds, read from the file.
fn db_rows(h: &mut Harness) -> (Vec<PathBuf>, i64) {
    let conn = crate::db::open(&h._dir.0.join("data/rosier.db")).unwrap();
    let sources = crate::db::sources(&conn).unwrap().into_iter().map(|s| s.path).collect();
    let items = crate::db::tests::sql(&conn).query_row("SELECT COUNT(*) FROM item", [], |r| r.get(0)).unwrap();
    (sources, items)
}

/// A library of 40 folders of 8 pictures, so the grid and the sidebar are both
/// longer than the window.
fn long_library(root: &Path) -> PathBuf {
    let lib = root.join("Long");
    for f in 0..40 {
        for k in 0..8 {
            picture(&lib.join(format!("f{f:02}/p{k}.png")), 16, 16, (f * 8 + k) as u8);
        }
    }
    lib
}

/// A one-pixel page.
const PAGE: &[u8] = b"P5\n1 1\n255\n\x80";

fn frame_changed(r: &Rosier, before: Option<(i32, i32)>) -> bool {
    r.viewer.panes[0].screen.frame.as_ref().map(|f| (i32::from(f.size(0).width), i32::from(f.size(0).height))) != before
}

/// Opens `name` of the library in the focused pane, through its folder.
fn open_named(h: &mut Harness, name: &str) {
    let i = h.wait_for(|r| r.lib.entries().named(name)).unwrap();
    let dir = h.read(|r| r.lib.entries()[i].path.parent().unwrap().to_path_buf());
    h.update(|r, cx| r.set_scope(Scope::Folder(dir), cx));
    h.update(|r, cx| r.open(i, cx));
    let f = h.read(|r| r.viewer.panes.focused());
    assert!(h.wait_frame(f), "{name}");
}

const COLUMN: rosier_media::book::Layout =
    rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };

/// The left button pressed and let go at `at`, the `count`th time in a row.
fn press(h: &mut Harness, at: gpui::Point<gpui::Pixels>, count: usize) {
    let (button, modifiers) = (gpui::MouseButton::Left, Modifiers::none());
    h.cx.simulate_event(gpui::MouseDownEvent {
        button,
        position: at,
        modifiers,
        click_count: count,
        first_mouse: false,
    });
    h.cx.simulate_event(gpui::MouseUpEvent { button, position: at, modifiers, click_count: count });
    h.said_all("the press");
    h.settle();
}

/// Turns the wheel by `lines` at `at`.
fn wheel(h: &mut Harness, at: gpui::Point<gpui::Pixels>, lines: f32, modifiers: Modifiers) {
    h.cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(point(0.0, lines)),
        modifiers,
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    h.said_all("the wheel");
    h.settle();
}

/// A point over pane 0's filmstrip, on the thumbnail two after the one shown.
fn over_the_strip(h: &mut Harness) -> gpui::Point<gpui::Pixels> {
    let ((x0, y0, w, ph), pos, n) =
        h.read(|r| (r.viewer.panes[0].view.rect, r.viewer.panes[0].pos, r.viewer.panes[0].items.len()));
    let slots = crate::viewer::ui::filmstrip::strip_slots(w, n);
    let (centre, _, _) = crate::viewer::ui::filmstrip::strip_window(pos, n, slots, 0.0);
    let top = h.read(|r| r.window.titlebar_h());
    point(px(x0 + w / 2.0 + ((pos + 2) as f32 - centre) * 62.0), px(top + y0 + ph - 108.0))
}

/// A page 800x1200, grey, with stripes 4 pixels wide that a page drawn small
/// loses.
fn striped_page() -> Vec<u8> {
    let img = image::RgbImage::from_fn(800, 1200, |x, _| image::Rgb([if x / 4 % 2 == 0 { 0 } else { 255 }; 3]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

impl Harness {
    /// Presses the right button in the middle of pane 0 and waits for the
    /// magnifier to have all it shows.
    fn magnify(&mut self) -> (f32, f32) {
        let (x, y, w, h) = self.read(|r| r.viewer.panes[0].view.rect);
        let at = (x + w / 2.0, y + h / 2.0 + self.read(|r| r.window.titlebar_h()));
        self.cx.simulate_mouse_move(point(px(at.0), px(at.1)), None, Modifiers::none());
        self.cx.simulate_mouse_down(point(px(at.0), px(at.1)), gpui::MouseButton::Right, Modifiers::none());
        assert!(self.loupe_done(), "the magnifier is up");
        at
    }

    fn loupe_done(&mut self) -> bool {
        self.wait_for(|r| {
            (r.viewer.magnifier.loupe().as_ref()?.shown.is_some() && !r.viewer.magnifier.is_busy()).then_some(())
        })
        .is_some()
    }

    /// The darkest and the lightest blue the magnifier shows along a line
    /// through its middle, and how often that line crosses between them.
    fn loupe_line(&mut self) -> (u8, u8, usize) {
        self.read(|r| {
            let image = r.viewer.magnifier.loupe().as_ref().unwrap().shown.as_ref().unwrap().0.clone();
            let size = image.size(0);
            let (w, h) = (i32::from(size.width) as usize, i32::from(size.height) as usize);
            let row = &image.as_bytes(0).unwrap()[h / 2 * w * 4..(h / 2 + 1) * w * 4];
            let v: Vec<u8> = row.chunks(4).map(|p| p[0]).collect();
            let turns = v.windows(2).filter(|p| (p[0] < 128) != (p[1] < 128)).count();
            (*v.iter().min().unwrap(), *v.iter().max().unwrap(), turns)
        })
    }
}

/// Opens four panes on four pictures, each with a fit of its own, and focuses
/// pane 2.
fn four_panes(h: &mut Harness) {
    use crate::pane::Fit;
    open_named(h, "img_0.jpg");
    h.update(|r, cx| {
        let items = r.viewer.panes[0].items.clone();
        r.set_split(4, cx);
        for (ix, fit) in [Fit::Contain, Fit::Cover, Fit::Stretch, Fit::Actual].into_iter().enumerate() {
            // Past trip/day2/late.jpg, which is alone in its folder.
            r.play_in_pane(ix, items[ix + 1], cx);
            r.viewer.panes[ix].state_mut().view.fit = fit;
        }
        r.viewer.set_focus(&mut r.tagging, &mut r.window, 2);
    });
    for ix in 0..4 {
        assert!(h.wait_frame(ix));
    }
}

/// What each pane shows (its file's name) and how.
fn on_panes(h: &mut Harness) -> Vec<(String, crate::pane::Fit)> {
    h.read(|r| {
        let name = |p: &crate::pane::Pane| {
            let file = p.current().and_then(|i| r.lib.path(i)).and_then(|p| p.file_name());
            file.map_or_default(|n| n.to_string_lossy().into_owned())
        };
        r.viewer.panes.iter().map(|p| (name(p), p.view.fit)).collect()
    })
}

/// Opens a comic of six pages in pane 0 and a picture in pane 1.
fn a_comic_and_a_picture(cx: &mut TestAppContext) -> Harness {
    let dir = TempDir::new("comic-aside");
    let src = library(&dir.0);
    let page = std::fs::read(src.join("pngs/shot_0.png")).unwrap();
    comic(&src.join("books/one.cbz"), std::iter::repeat_n(page, 6));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let find = |h: &mut Harness, name: &str| h.read(|r| r.lib.entries().named(name));
    let (book, other) = (find(&mut h, "one.cbz").unwrap(), find(&mut h, "img_1.jpg").unwrap());
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, book, cx);
        r.play_in_pane(1, other, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    assert!(h.wait_frame(0) && h.wait_frame(1));
    h
}

/// A book taken away before its pages are listed has no page to come back
/// to but the one noted in the library.
#[test]
fn a_book_put_away_as_it_opens_notes_no_page() {
    let mut p = crate::pane::Pane::at_place(0);
    p.put_away(Some("/x/a.cbz".into()));
    assert!(p.reading.back_at.is_none());
    p.put_away(Some("/x/a.png".into()));
    assert!(p.reading.back_at.is_some(), "a picture can be in a column");
}

#[test]
fn a_paused_video_asks_for_no_redraw() {
    use crate::app::video_moved;
    // Paused: the same place, length and volume tick after tick.
    assert!(!video_moved((12.5, 60.0), (12.5, 60.0), 0.8, 0.8));
    // Playing, its length read, or its volume turned: a redraw.
    assert!(video_moved((12.5, 60.0), (12.7, 60.0), 0.8, 0.8));
    assert!(video_moved((0.0, 0.0), (0.0, 60.0), 0.8, 0.8));
    assert!(video_moved((12.5, 60.0), (12.5, 60.0), 0.8, 0.5));
}

#[test]
fn a_long_book_flips_through_twelve_pages_from_the_cover_to_the_last() {
    assert_eq!(crate::browser::tile_play::flip_pages(3), vec![0, 1, 2]);
    let picks = crate::browser::tile_play::flip_pages(100);
    assert_eq!(picks.len(), 12);
    assert_eq!((picks[0], picks[11]), (0, 99));
    assert!(picks.windows(2).all(|w| w[0] < w[1]));
}

fn video_frame(width: u32) -> rosier_media::video::Msg {
    rosier_media::video::Msg::Frame {
        image: rosier_media::pixels::Bgra { width, height: 4, pixels: vec![40; width as usize * 16] },
        strip: None,
        #[cfg(feature = "devtools")]
        epoch: 0,
    }
}

/// Gives the library `files` in place of those it has, as a rescan does.
fn relist(r: &mut Rosier, files: Vec<rosier_media::media::Entry>, cx: &mut gpui::Context<Rosier>) {
    let index = crate::library::Index::build(r.lib.sources(), files);
    r.replace_library(crate::library::Fresh::Files(index), None, cx);
}

fn remove_from_library(r: &mut Rosier, path: &Path, cx: &mut gpui::Context<Rosier>) {
    let left = r.lib.entries().iter().filter(|e| e.path != path).cloned().collect();
    relist(r, left, cx);
}

fn ready_color(entry: usize, value: u8) -> crate::pane::Ready {
    let b = rosier_media::pixels::Bgra { width: 8, height: 8, pixels: [value, value, value, 255].repeat(64) };
    crate::pane::Ready {
        sphere: None,
        entry: Some(nr(entry)),
        long: 1280,
        image: crate::render_images::to_render_image(b.clone()).unwrap(),
        strip: b,
        full: (8, 8),
        partial: false,
        complete: true,
        first_missing: false,
    }
}

fn prepare_detail(p: &mut crate::pane::Pane, entry: usize) {
    p.state_mut().screen.shown = Some(nr(entry));
    p.state_mut().screen.frame = Some(ready_color(entry, 10).image);
    p.state_mut().view.full = (64, 64);
    p.state_mut().view.rect = (0.0, 0.0, 64.0, 64.0);
    (p.state_mut().view.px_size, p.state_mut().view.laid_out) = ((64, 64), true);
    p.state_mut().view.zoom = 2.0;
    assert!(p.wants_detail());
}

fn prepare_strip(p: &mut crate::pane::Pane, entry: usize) {
    p.state_mut().list.queue.items = vec![nr(entry)];
    p.state_mut().reading.layout =
        Some(rosier_media::book::Layout { spread: false, vertical: true, ..Default::default() });
    p.state_mut().view.rect = (0.0, 0.0, 600.0, 900.0);
    (p.state_mut().view.px_size, p.state_mut().view.laid_out) = ((600, 900), true);
}

/// Presses the left button at `at`, then lets it go right after a rescan
/// that took the file `gone` out, before the window is drawn again.
fn click_across_a_rescan(h: &mut Harness, at: gpui::Point<gpui::Pixels>, gone: i64) {
    h.cx.simulate_mouse_down(at, gpui::MouseButton::Left, Modifiers::none());
    let view = h.view.clone();
    h.cx.update(|window, cx| {
        view.update(cx, |r, cx| {
            let left = r.lib.entries().iter().filter(|e| e.id != gone).cloned().collect();
            relist(r, left, cx);
        });
        let up = gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
        };
        window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
    });
    h.settle();
}

/// A right-click on the sidebar folder opens its menu, and the pointer on
/// "Color ▸" shows its colors.
fn open_color_menu(h: &mut Harness) {
    let src = h.read(|r| r.lib.sources()[0].path.clone());
    let row = crate::ui::drawn_bounds("side-src-0").expect("the folder's row").center();
    h.cx.simulate_mouse_down(row, gpui::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, gpui::MouseButton::Right, Modifiers::none());
    h.settle();
    let menu = |h: &mut Harness| {
        h.read(|r| r.shell.menus.folder_menu().cloned()).map(|menu| (menu.dir, menu.top, menu.colors))
    };
    assert_eq!(menu(h), Some((src.clone(), true, false)));
    let color = crate::ui::drawn_bounds("folder-menu-color").expect("the Color row").center();
    h.cx.simulate_mouse_move(color, None, Modifiers::none());
    h.settle();
    assert_eq!(menu(h), Some((src, true, true)));
    let color = crate::ui::drawn_bounds("folder-menu-color").expect("the Color row");
    let first = crate::ui::drawn_bounds("color-menu-0").expect("the first color");
    assert!(first.left() >= color.right(), "{first:?} is right of {color:?}");
}
