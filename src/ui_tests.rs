//! Drives the real view in gpui's test harness: a library of generated
//! pictures on disk, keys and clicks in, state and drawn frames checked.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui::{Entity, ListOffset, Modifiers, TestAppContext, VisualTestContext, point, px};

use crate::app::{PaneMenu, Rosier, Screen};
use crate::library::{KindFilter, Scope, SortBy, Subfolders};
use crate::mpv::TrackKind;
use crate::test_dir::TempDir;

mod aside;
mod book_strip;
mod comic_info;
mod pointer;
mod presses;
mod random;
mod recent;

#[gpui::test]
fn tiled_planar_tiff_opened_directly_finishes(cx: &mut TestAppContext) {
    let dir = TempDir::new("planar-tiff-open");
    let path = dir.0.join("image.tif");
    std::fs::write(&path, crate::test_tiff::tiled_planar(8)).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![path]);
    assert!(h.wait_for(|r| (r.panes[0].frame.is_some() || r.panes[0].error.is_some()).then_some(())).is_some());
}

#[gpui::test]
fn tiled_planar_tiff_finishes_and_other_images_still_open(cx: &mut TestAppContext) {
    let dir = TempDir::new("planar-tiff");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.tif"), crate::test_tiff::tiled_planar(8)).unwrap();
    picture(&src.join("b.png"), 32, 32, 1);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.thumbs.pending == 0).then_some(())).is_some());
    assert!(h.read(|r| r.thumbs.get(0).is_some() || r.thumbs.failed(0)));
    assert!(h.read(|r| r.thumbs.get(1).is_some()));
    h.update(|r, cx| r.open(0, cx));
    assert!(h.wait_for(|r| (r.panes[0].frame.is_some() || r.panes[0].error.is_some()).then_some(())).is_some());
    h.update(|r, cx| r.open(1, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.panes[0].error.is_none()));
}

/// Writes a small gradient picture; the extension picks the format.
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
    crate::book::tests::zip_of(path, &files);
}

/// A library folder: `trip/` with JPEGs, `trip/day2/` with one, `pngs/`
/// with PNGs, and an unreadable file at the top.
fn library(root: &Path) -> PathBuf {
    let src = root.join("Pictures");
    for i in 0..6u8 {
        picture(&src.join(format!("trip/img_{i}.jpg")), 64 + 8 * u32::from(i), 48, i * 40);
    }
    picture(&src.join("trip/day2/late.jpg"), 40, 80, 9);
    for i in 0..3u8 {
        picture(&src.join(format!("pngs/shot_{i}.png")), 32, 32, i * 70);
    }
    std::fs::write(src.join("broken.jpg"), b"not a picture").unwrap();
    src
}

/// The modifier rosier's shortcuts take (keys::shortcut), Command on macOS
/// and Control elsewhere.
fn shortcut_mods() -> Modifiers {
    if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() }
}

struct Harness {
    view: Entity<Rosier>,
    cx: VisualTestContext,
    _dir: TempDir,
}

impl Harness {
    /// Opens rosier on a fresh database. With `folder`, the library starts
    /// with it; without, onboarding shows.
    fn open(cx: &mut TestAppContext, folder: bool) -> Self {
        let dir = TempDir::new("app");
        let initial = if folder { vec![library(&dir.0)] } else { Vec::new() };
        Self::open_in(cx, dir, initial)
    }

    /// Quits and starts rosier again on the same database.
    fn restart(self, cx: &mut TestAppContext) -> Self {
        let Harness { cx: mut old, _dir: dir, view } = self;
        drop(view);
        old.update(|window, _| window.remove_window());
        // What the closing window gave to be saved is written first, as
        // quitting waits for it.
        old.run_until_parked();
        Self::open_in(cx, dir, Vec::new())
    }

    fn open_in(cx: &mut TestAppContext, dir: TempDir, initial: Vec<PathBuf>) -> Self {
        // rosier's own threads schedule gpui work, which the test scheduler otherwise flags.
        cx.executor().allow_parking();
        let db_path = dir.0.join("data/rosier.db");
        let window = cx.add_window(|_, cx| {
            let mut r = Rosier::new(db_path, initial, None, cx);
            r.register_app = false;
            r
        });
        let view = window.root(cx).unwrap();
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        let mut h = Harness { view, cx: vcx, _dir: dir };
        h.settle();
        h
    }

    /// Runs pending work, waits for thumbnail and decode threads, and draws.
    fn settle(&mut self) {
        for _ in 0..50 {
            self.cx.run_until_parked();
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
            let busy = self.read(|r| r.indexing || r.thumbs.pending > 0);
            if !busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Settles until `f` gives something, for up to 30 s: background work
    /// (rescans, video lengths, full-size decodes) takes several times
    /// longer on a 4-core CI runner under coverage than here.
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

    /// Types `keys`. The tests write shortcuts with ctrl, which is
    /// Command on macOS (keys::shortcut).
    fn keys(&mut self, keys: &str) {
        let keys = if cfg!(target_os = "macos") { keys.replace("ctrl-", "cmd-") } else { keys.to_string() };
        self.cx.simulate_keystrokes(&keys);
        self.settle();
    }

    fn name(&mut self, i: Option<usize>) -> String {
        self.read(|r| {
            i.and_then(|i| r.lib.path(i)).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
    }

    fn selected_name(&mut self) -> String {
        let i = self.read(|r| r.selected);
        self.name(i)
    }

    /// Waits until pane `ix` shows a decoded frame (or gives up).
    fn wait_frame(&mut self, ix: usize) -> bool {
        self.wait_for(|r| r.panes[ix].frame.is_some().then_some(())).is_some()
    }
}

/// The folders and files the library database holds, read from the file.
fn db_rows(h: &mut Harness) -> (Vec<PathBuf>, i64) {
    let conn = crate::db::open(&h._dir.0.join("data/rosier.db")).unwrap();
    let sources = crate::db::sources(&conn).unwrap().into_iter().map(|s| s.path).collect();
    let items = conn.query_row("SELECT COUNT(*) FROM item", [], |r| r.get(0)).unwrap();
    (sources, items)
}

/// Double-clicking a photo (rosier started with the file) opens that photo,
/// not the library, with the other files of its folder to step through.
/// It is only looked at. The library takes nothing in, and after quitting
/// nothing of it is left.
#[gpui::test]
fn a_file_on_the_command_line_opens_in_the_viewer_without_joining_the_library(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let file = src.join("trip/img_3.jpg");
    let mut h = Harness::open_in(cx, dir, vec![file.clone()]);
    assert!(h.wait_frame(0), "the photo is shown");
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(file.canonicalize().unwrap()));
    // The pane goes through the photo's own folder, not its subfolders.
    assert!(h.wait_for(|r| (r.panes[0].items.len() == 6).then_some(())).is_some(), "the folder is queued");
    h.keys("right");
    let next = h.read(|r| r.panes[0].current());
    assert_eq!(h.name(next), "img_4.jpg");
    // Stars given while looking are not kept either.
    h.update(|r, cx| {
        let i = r.panes[0].current().unwrap();
        r.set_rating(i, 5, cx);
    });
    assert_eq!(h.read(|r| r.lib.sources.len()), 0, "the folder is not a library folder");
    assert_eq!(db_rows(&mut h), (Vec::new(), 0), "nothing is written to the library");
    // Back from the viewer, the empty library asks for folders.
    h.keys("escape");
    assert_eq!(h.read(|r| r.screen), Screen::Onboarding);
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.screen), Screen::Onboarding, "the next start has nothing of it");
    assert_eq!(db_rows(&mut h), (Vec::new(), 0));
}

/// Started again with a photo from a library that is already indexed: the
/// photo shows, with its whole folder around it.
#[gpui::test]
fn a_file_on_the_command_line_opens_in_an_indexed_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.lib.sources[0].path.join("trip/img_1.jpg"));
    let Harness { cx: mut old, _dir: dir, .. } = h;
    old.update(|window, _| window.remove_window());
    let mut h = Harness::open_in(cx, dir, vec![file.clone()]);
    assert!(h.wait_frame(0), "the photo is shown");
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(file));
    assert_eq!(h.read(|r| r.lib.entries.len()), 11, "the whole library is read");
    h.keys("left");
    let prev = h.read(|r| r.panes[0].current());
    assert_eq!(h.name(prev), "img_0.jpg");
}

/// A photo from outside the library, opened while the library has other
/// folders, shows with its folder, and the library stays as it was.
#[gpui::test]
fn a_file_outside_the_library_is_looked_at_without_joining_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let before = db_rows(&mut h);
    let elsewhere = h._dir.0.join("Downloads");
    for i in 0..3u8 {
        picture(&elsewhere.join(format!("dl_{i}.png")), 20, 20, i);
    }
    picture(&elsewhere.join("sub/deeper.png"), 20, 20, 9);
    let Harness { cx: mut old, _dir: dir, .. } = h;
    old.update(|window, _| window.remove_window());
    let file = dir.0.join("Downloads/dl_1.png");
    let mut h = Harness::open_in(cx, dir, vec![file.clone()]);
    assert!(h.wait_frame(0), "the photo is shown");
    assert!(h.wait_for(|r| (r.panes[0].items.len() == 3 && !r.indexing).then_some(())).is_some());
    assert_eq!(h.read(|r| r.lib.sources.len()), 1);
    h.keys("escape");
    assert_eq!(h.read(|r| (r.screen, r.shown.len())), (Screen::Browse, 11), "the library lists its own files");
    assert_eq!(h.read(|r| r.lib.side_folders.iter().map(Vec::len).sum::<usize>()), 3, "the sidebar too");
    assert_eq!(db_rows(&mut h), before);
    // Added to the library after all, the folder's files are the library's
    // and the viewer stays on the photo.
    h.update(|r, cx| r.dropped(std::slice::from_ref(&elsewhere), None, cx));
    let added = h.wait_for(|r| (r.lib.sources.len() == 2 && !r.indexing).then_some(()));
    assert!(added.is_some(), "the dropped folder joins the library");
    assert_eq!(db_rows(&mut h).1, before.1 + 4);
    let shown = h.read(|r| r.panes[0].current().map(|i| r.lib.entries[i].clone()));
    let shown = shown.expect("the pane keeps its photo");
    assert_eq!(shown.path, file.canonicalize().unwrap());
    assert!(shown.id > 0, "and it is the library's file now");
}

/// Files from two folders outside the library are dropped on two panes.
/// Each pane keeps its own, and stars given to one stay when the library reads
/// itself again (a folder added meanwhile).
#[gpui::test]
fn two_folders_looked_at_stay_side_by_side(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = (h._dir.0.join("A/one.png"), h._dir.0.join("B/two.png"));
    picture(&a, 20, 20, 1);
    picture(&b, 20, 20, 2);
    let shown = |r: &Rosier, ix: usize| r.panes[ix].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&a), None, cx));
    assert!(h.wait_frame(0));
    h.keys("2");
    h.update(|r, cx| r.dropped(std::slice::from_ref(&b), Some(1), cx));
    assert!(h.wait_frame(1));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert_eq!(h.read(|r| shown(r, 0)), Some(a.canonicalize().unwrap()), "pane 1 keeps the first folder's file");
    assert_eq!(h.read(|r| shown(r, 1)), Some(b.canonicalize().unwrap()));
    h.update(|r, cx| {
        let i = r.panes[0].current().unwrap();
        r.set_rating(i, 4, cx);
    });
    let other = h._dir.0.join("More");
    picture(&other.join("x.png"), 20, 20, 3);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&other), None, cx));
    assert!(h.wait_for(|r| (r.lib.sources.len() == 2 && !r.indexing).then_some(())).is_some());
    assert_eq!(h.read(|r| shown(r, 0)), Some(a.canonicalize().unwrap()));
    assert_eq!(h.read(|r| r.panes[0].current().map(|i| r.lib.rating(i))), Some(4), "its stars stay while rosier runs");
}

/// rosier started on a file from outside the library, after a run that
/// left a library photo open. The next ordinary start opens that photo
/// again, as if the file had never been looked at.
#[gpui::test]
fn a_file_looked_at_leaves_the_session_before_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.lib.sources[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.lib.find(&photo).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    let h = h.restart(cx);
    let Harness { cx: mut old, _dir: dir, .. } = h;
    old.update(|window, _| window.remove_window());
    let outside = dir.0.join("Downloads/dl.png");
    picture(&outside, 20, 20, 1);
    let mut h = Harness::open_in(cx, dir, vec![outside]);
    assert!(h.wait_frame(0));
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0), "the library photo opens again");
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(photo));
}

/// A folder is looked at, then added to the library and scanned. Its files
/// are the library's only, so one deleted afterwards is gone from the
/// lists, not kept by the copy made when it was looked at.
#[gpui::test]
fn a_folder_looked_at_and_added_leaves_no_copy(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h._dir.0.join("Trip");
    picture(&trip.join("Day/a.png"), 20, 20, 1);
    let file = trip.join("Day/a.png");
    h.update(|r, cx| r.dropped(std::slice::from_ref(&file), None, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.dropped(std::slice::from_ref(&trip), None, cx));
    assert!(h.wait_for(|r| (r.lib.sources.len() == 2 && !r.indexing).then_some(())).is_some());
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    let canon = file.canonicalize().unwrap();
    std::fs::remove_file(&file).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let gone = h.wait_for(|r| (!r.indexing && r.lib.find(&canon).is_none()).then_some(()));
    let left: Vec<i64> =
        h.read(|r| r.lib.entries.iter().filter(|e| e.path.ends_with("Day/a.png")).map(|e| e.id).collect());
    assert!(gone.is_some(), "the deleted file is still listed: {left:?}");
}

/// A file made in a folder already looked at opens when it is dropped, as
/// the folder is read again for it.
#[gpui::test]
fn a_new_file_in_a_folder_looked_at_opens(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = (h._dir.0.join("Downloads/a.png"), h._dir.0.join("Downloads/b.png"));
    picture(&a, 20, 20, 1);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&a), None, cx));
    assert!(h.wait_frame(0));
    picture(&b, 20, 20, 2);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&b), None, cx));
    let b = b.canonicalize().unwrap();
    let shown = h.wait_for(|r| {
        let cur = r.panes[0].current().and_then(|i| r.lib.path(i));
        (cur == Some(b.as_path()) && r.panes[0].items.len() == 2).then_some(())
    });
    assert!(shown.is_some(), "the new file opens with its folder");
}

/// A file dropped from outside, then a library tile opened before the
/// dropped file's folder is read. The tile chosen last stays.
#[gpui::test]
fn a_tile_opened_after_a_drop_is_not_replaced_by_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let outside = h._dir.0.join("Downloads/dl.png");
    picture(&outside, 20, 20, 1);
    let tile = h.read(|r| r.lib.sources[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.lib.find(&tile).filter(|_| !r.indexing)).unwrap();
    h.cx.update(|_, cx| {
        h.view.update(cx, |r, cx| {
            r.dropped(std::slice::from_ref(&outside), None, cx);
            r.open(i, cx);
        });
    });
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(tile));
}

/// A file from outside dropped, then a library file dropped on the same
/// pane while the first is read. The second stays.
#[gpui::test]
fn a_second_drop_on_a_pane_is_not_replaced_by_the_first(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let outside = h._dir.0.join("Downloads/dl.png");
    picture(&outside, 20, 20, 1);
    let tile = h.read(|r| r.lib.sources[0].path.join("trip/img_2.jpg"));
    assert!(h.wait_for(|r| r.lib.find(&tile).filter(|_| !r.indexing)).is_some());
    h.cx.update(|_, cx| {
        h.view.update(cx, |r, cx| {
            r.dropped(std::slice::from_ref(&outside), Some(0), cx);
            r.dropped(std::slice::from_ref(&tile), Some(0), cx);
        });
    });
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(tile));
}

/// Folders looked at one after another in the same pane. Only the one it
/// shows is kept, not every folder ever opened.
#[gpui::test]
fn folders_looked_at_and_left_are_let_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    for k in 0..3u8 {
        let file = h._dir.0.join(format!("Out{k}/f.png"));
        picture(&file, 20, 20, k);
        h.update(|r, cx| r.dropped(std::slice::from_ref(&file), Some(0), cx));
        let file = file.canonicalize().unwrap();
        assert!(
            h.wait_for(|r| (r.panes[0].current().and_then(|i| r.lib.path(i)) == Some(file.as_path())).then_some(()))
                .is_some()
        );
    }
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    let looked = h.read(|r| r.lib.entries.iter().filter(|e| !crate::library::kept(e.id)).count());
    assert_eq!(looked, 1, "only the folder on screen is kept");
}

#[gpui::test]
fn onboarding_adds_the_picked_folders(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    assert_eq!(h.read(|r| r.screen), Screen::Onboarding);
    let src = library(&h._dir.0);
    h.update(|r, cx| r.folders_picked(vec![src.clone(), src.clone()], cx));
    assert_eq!(h.read(|r| r.pending_sources.len()), 1, "the same folder is listed once");
    // The other keys do nothing on the first screen, and the shortcut sheet
    // says so: Enter and full screen only.
    h.keys("right 2 ctrl-enter");
    assert_eq!(h.read(|r| r.screen), Screen::Onboarding);
    assert_eq!(h.read(|r| r.help_groups().iter().map(|(_, rows)| rows.len()).sum::<usize>()), 2);
    // Enter presses "Open" once a folder is listed.
    h.keys("enter");
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    assert_eq!(h.read(|r| r.lib.entries.len()), 11);
}

#[gpui::test]
fn a_click_on_the_drop_area_opens_the_folder_picker(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    assert_eq!(h.read(|r| r.screen), Screen::Onboarding);
    // Down the middle of the window only the drop area takes a click. The
    // buttons sit at the sides, and the words above it are not buttons.
    // The clicks start below the title bar that rosier draws on macOS and
    // Windows, where a press moves the window.
    let size = h.cx.update(|window, _| window.viewport_size());
    let x = size.width / 2.0;
    let mut y = px(h.read(|r| r.titlebar_h) + 4.0);
    while y < size.height && !h.cx.did_prompt_for_paths() {
        h.cx.simulate_click(point(x, y), Modifiers::none());
        h.settle();
        y += px(12.0);
    }
    assert!(h.cx.did_prompt_for_paths(), "no click down the middle opened the folder picker");
    let src = library(&h._dir.0);
    let picked = src.clone();
    h.cx.simulate_path_prompt_response(move |_| Some(vec![picked]));
    h.settle();
    assert_eq!(h.read(|r| r.pending_sources.clone()), vec![src]);
}

#[gpui::test]
fn onboarding_takes_dropped_folders_and_files(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let src = library(&h._dir.0);
    let other = h._dir.0.join("Other/pic.png");
    picture(&other, 16, 16, 2);
    // The first screen takes folders only. A dropped picture does not bring
    // its folder, and what does not exist is ignored.
    let dropped = [src.clone(), other, h._dir.0.join("missing")];
    h.update(|r, cx| r.dropped(&dropped, None, cx));
    assert_eq!(h.read(|r| r.screen), Screen::Onboarding, "nothing opens before Open is pressed");
    assert_eq!(h.read(|r| r.pending_sources.clone()), vec![src.clone()]);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&src), None, cx));
    assert_eq!(h.read(|r| r.pending_sources.len()), 1, "dropped again: listed once");
    // Two more folders dropped at once are both listed, each once.
    let (third, fourth) = (h._dir.0.join("Third"), h._dir.0.join("Fourth"));
    picture(&third.join("a.png"), 16, 16, 3);
    picture(&fourth.join("b.png"), 16, 16, 4);
    let more = [third.clone(), fourth.clone(), third.clone()];
    h.update(|r, cx| r.dropped(&more, None, cx));
    assert_eq!(h.read(|r| r.pending_sources.clone()), vec![src.clone(), third, fourth]);
    h.update(|r, cx| r.finish_folder_step(cx));
    assert_eq!(h.read(|r| r.lib.entries.len()), 13);
}

#[gpui::test]
fn the_grid_moves_with_the_keyboard(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert_eq!(h.read(|r| (r.screen, r.shown.len())), (Screen::Browse, 11));
    assert_eq!(h.selected_name(), "broken.jpg");
    h.keys("right");
    assert_eq!(h.selected_name(), "shot_0.png");
    h.keys("end");
    assert_eq!(h.selected_name(), "img_5.jpg");
    h.keys("home");
    assert_eq!(h.selected_name(), "broken.jpg");
    h.keys("left");
    assert_eq!(h.selected_name(), "broken.jpg", "stops at the first tile");
    let cols = h.read(|r| r.cols);
    h.keys("down");
    let below = h.read(|r| r.rows.order.get(cols.min(10)).copied());
    assert_eq!(h.read(|r| r.selected), below);
    h.keys("up pagedown");
    assert_eq!(
        h.read(|r| r.rows.row_of(r.selected.unwrap())),
        h.read(|r| Some(r.rows.rows.len() - 1)),
        "PageDown stops on the last row"
    );
    h.keys("pageup j k l h");
    assert_eq!(h.selected_name(), "broken.jpg");
    // The status bar names the selected file, so the keys need no pointer.
    h.keys("right");
    assert!(
        h.read(|r| r.status_meta().iter().any(|m| m.starts_with("shot_0.png ("))),
        "{:?}",
        h.read(|r| r.status_meta())
    );
    h.keys("left");
    // While folders are read it says so.
    h.update(|r, _| r.indexing = true);
    assert!(h.read(|r| r.status_meta().iter().any(|m| m == "Checking folders…")));
    h.update(|r, _| r.indexing = false);
    // Thumbnails were made for every readable tile on screen.
    let (made, failed) = h.read(|r| {
        let made = (0..11).filter(|&i| r.thumbs.get(i).is_some()).count();
        let failed = (0..11).filter(|&i| r.thumbs.failed(i)).count();
        (made, failed)
    });
    assert_eq!((made, failed), (10, 1));
}

#[gpui::test]
fn the_search_box_narrows_the_grid_as_you_type(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert_eq!(h.read(|r| r.shown.len()), 11);
    h.keys("ctrl-f");
    // Typed letters are text, not shortcuts, so F does not favorite a file.
    h.keys("s h o f");
    assert_eq!(h.read(|r| r.shown.len()), 0, "nothing is named \"shof\"");
    h.keys("backspace");
    assert_eq!(h.read(|r| r.shown.len()), 3, "shot_0 to shot_2");
    assert!(h.read(|r| r.lib.favorites.is_empty()));
    // A folder's name matches the files below it, and every word has to.
    h.keys("escape");
    assert_eq!(h.read(|r| r.shown.len()), 11, "Esc empties the box");
    h.keys("t r i p space l a t e");
    assert_eq!(h.read(|r| r.shown.len()), 1);
    // Enter gives the keys to the tiles, on the first match.
    h.keys("enter");
    assert_eq!(h.selected_name(), "late.jpg");
    h.keys("f");
    assert_eq!(h.read(|r| r.lib.favorites.len()), 1, "back on the tiles, F favorites");
    // The search stays while the list changes.
    let trip = h.read(|r| r.lib.sources[0].path.join("trip"));
    h.update(|r, cx| r.set_scope(Scope::Folder(trip), cx));
    assert_eq!(h.read(|r| r.shown.len()), 1);
    // Text the IME is still composing is not searched for.
    h.update(|r, cx| r.search.update(cx, |s, cx| s.set_composing("ｐｎｇ", cx)));
    assert_eq!(h.read(|r| r.shown.len()), 1);
    h.update(|r, cx| r.search.update(cx, |s, cx| s.set_text("ｉｍｇ＿３", cx)));
    assert_eq!(h.read(|r| r.shown.len()), 1, "full-width letters match");
    let first = h.read(|r| r.shown.first().copied());
    assert_eq!(h.name(first), "img_3.jpg");
    // After a picture is opened and closed, the library comes back with
    // the same words in the box and the same tiles.
    h.keys("enter enter");
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    h.keys("escape");
    assert_eq!(h.read(|r| (r.screen, r.shown.len())), (Screen::Browse, 1));
    let view = h.view.clone();
    let text = h.cx.update(|_, cx| view.read(cx).search.read(cx).text());
    assert_eq!(text, "ｉｍｇ＿３");
}

/// The search box clicked (focused without Ctrl+F) under the help sheet and
/// while the sidebar had the keys, the IME composing over selected words,
/// and a click on a stale line.
#[gpui::test]
fn the_search_box_keeps_to_the_library_it_narrows(cx: &mut TestAppContext) {
    use gpui::{EntityInputHandler as _, Focusable as _};
    let mut h = Harness::open(cx, true);
    let view = h.view.clone();
    let click_box = |h: &mut Harness| {
        let view = view.clone();
        h.cx.update(|window, cx| {
            let focus = view.read(cx).search.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        h.settle();
    };
    // Under the help sheet the box takes no text, and Esc closes the sheet.
    h.keys("?");
    assert!(h.read(|r| r.show_help));
    click_box(&mut h);
    h.keys("s escape");
    assert_eq!(h.read(|r| (r.show_help, r.shown.len())), (false, 11));
    // With the keys in the sidebar, Enter in the box gives them to the
    // tiles, on the first match.
    h.keys("tab");
    assert!(h.read(|r| r.side_cursor.is_some()));
    click_box(&mut h);
    h.keys("s h o t");
    assert_eq!(h.read(|r| r.shown.len()), 3);
    h.keys("right enter");
    assert_eq!(h.read(|r| r.side_cursor.clone()), None);
    assert_eq!(h.selected_name(), "shot_0.png");
    // Ctrl+F, then Enter on the same words, selects the first match again.
    h.keys("right right ctrl-f enter");
    assert_eq!(h.selected_name(), "shot_0.png");
    // The IME composing over the selected words leaves the search alone.
    h.keys("ctrl-f");
    h.cx.update(|window, cx| {
        view.read(cx)
            .search
            .clone()
            .update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "ねこ", None, window, cx));
    });
    h.settle();
    assert_eq!(h.read(|r| r.shown.len()), 3, "still the shots");
    h.cx.update(|window, cx| view.read(cx).search.clone().update(cx, |s, cx| s.unmark_text(window, cx)));
    h.settle();
    assert_eq!(h.read(|r| r.shown.len()), 0, "nothing is named ねこ");
    // With help opened from the title bar while the box has the keys, Esc
    // closes the help and leaves the words.
    h.keys("ctrl-f");
    h.update(|r, cx| r.toggle_help(cx));
    h.keys("escape");
    assert!(h.read(|r| !r.show_help));
    let text = h.cx.update(|_, cx| view.read(cx).search.read(cx).text());
    assert_eq!(text, "ねこ");
    click_box(&mut h);
    // After a click hit-tested on a longer line than the text, the cursor
    // stays in the text, and typing goes on without a panic.
    h.cx.update(|_, cx| view.read(cx).search.clone().update(cx, |s, cx| s.move_to(999, cx)));
    h.keys("a");
    let text = h.cx.update(|_, cx| view.read(cx).search.read(cx).text());
    assert_eq!(text, "ねこa");
}

/// The rows a page holds come from the list's real height, also when the
/// search box takes a row above the tiles (no title bar of rosier's).
#[gpui::test]
fn a_page_of_rows_is_the_lists_height(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // On Linux the test window has no title bar of rosier's, so the search
    // box is above the tiles. macOS and Windows always have one.
    let (grid_h, list_h) = h.read(|r| (r.grid_h, f32::from(r.list.viewport_bounds().size.height)));
    // Within the panel's two border lines.
    assert!((grid_h - list_h).abs() <= 4.0, "grid_h {grid_h} against the list's {list_h}");
}

#[gpui::test]
fn filters_and_sort_change_what_the_grid_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.lib.sources[0].path.join("trip"));
    h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
    assert_eq!(h.read(|r| r.shown.len()), 7);
    h.update(|r, _| {
        r.kind = KindFilter::Videos;
        r.recompute_shown();
    });
    assert_eq!(h.read(|r| r.shown.len()), 0, "no videos here");
    h.update(|r, cx| {
        r.kind = KindFilter::Photos;
        r.sort = SortBy::Size;
        r.recompute_shown();
        r.set_scope(Scope::All, cx);
    });
    assert_eq!(h.read(|r| r.shown.len()), 11);
    h.update(|r, _| {
        r.sort = SortBy::Date;
        r.recompute_shown();
    });
    // The sidebar lists the source's folders, each before its subfolders,
    // with their counts.
    let folders = h.read(|r| r.lib.side_folders[0].iter().map(|f| (f.name.clone(), f.count.all)).collect::<Vec<_>>());
    assert_eq!(folders, vec![("pngs".to_string(), 3), ("trip".to_string(), 7), ("day2".to_string(), 1)]);
}

#[gpui::test]
fn a_deep_folder_opens_the_sidebar_folders_above_it_and_can_show_only_its_own_files(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.lib.sources[0].path.join("trip"));
    let day2 = trip.join("day2");
    assert!(h.read(|r| r.open_folders.is_empty()), "subfolders start closed");
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    assert_eq!(
        h.read(|r| r.open_folders.clone()),
        HashSet::from([trip.clone()]),
        "only the folders between it and its source open"
    );
    h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
    assert_eq!(h.read(|r| r.shown.len()), 7);
    h.update(|r, _| {
        r.subfolders = Subfolders::Excluded;
        r.recompute_shown();
    });
    assert_eq!(h.read(|r| r.shown.len()), 6, "day2's picture is left out");
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    assert_eq!(h.read(|r| r.subfolders), Subfolders::Included, "the choice lasts until the next folder");
    // The folder a restart opens on is listed too, with its subfolders.
    h.update(|r, _| {
        r.subfolders = Subfolders::Excluded;
        r.save_session();
    });
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.scope.clone()), Scope::Folder(day2));
    assert_eq!(h.read(|r| (r.open_folders.clone(), r.subfolders)), (HashSet::from([trip]), Subfolders::Included));
}

#[gpui::test]
fn the_keys_walk_the_sidebar_tree_as_in_vs_code(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let (pngs, trip, day2) = (src.join("pngs"), src.join("trip"), src.join("trip").join("day2"));
    let start = h.read(|r| r.scope.clone());
    let at = |h: &mut Harness| h.read(|r| r.side_cursor.clone());
    h.keys("tab");
    assert_eq!(at(&mut h), Some(start.clone()), "Tab starts on the list shown");
    h.keys("end");
    assert_eq!(at(&mut h), Some(Scope::Folder(trip.clone())));
    h.keys("right");
    assert!(h.read(|r| r.open_folders.contains(&trip)), "Right opens a closed folder");
    assert_eq!(at(&mut h), Some(Scope::Folder(trip.clone())), "and stays on it");
    h.keys("right");
    assert_eq!(at(&mut h), Some(Scope::Folder(day2)), "then goes to its first subfolder");
    h.keys("left");
    assert_eq!(at(&mut h), Some(Scope::Folder(trip.clone())), "Left goes up from a folder with none");
    h.keys("left");
    assert!(h.read(|r| !r.open_folders.contains(&trip)), "then closes the open folder");
    h.keys("left");
    assert_eq!(at(&mut h), Some(Scope::Folder(src)), "and goes up to the library folder");
    h.keys("down");
    assert_eq!(at(&mut h), Some(Scope::Folder(pngs.clone())));
    assert_eq!(h.read(|r| r.scope.clone()), start, "moving does not change the grid");
    h.keys("enter");
    assert_eq!(
        h.read(|r| (r.scope.clone(), r.side_cursor.clone())),
        (Scope::Folder(pngs.clone()), Some(Scope::Folder(pngs)))
    );
    // Back to the tiles: the arrows select tiles again.
    h.keys("tab right");
    assert_eq!(h.read(|r| (r.side_cursor.clone(), r.selected.is_some())), (None, true));
    // Ctrl+B hides the sidebar, and Tab leaves the keys with the tiles.
    h.keys("ctrl-b tab");
    assert_eq!(at(&mut h), None);
}

#[gpui::test]
fn the_sidebar_cursor_and_tree_stay_right_after_the_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let (trip, day2) = (src.join("trip"), src.join("trip").join("day2"));
    // With the cursor on day2, closing trip with its arrow moves the cursor
    // up to trip, which is still listed.
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    h.keys("tab");
    assert_eq!(h.read(|r| r.side_cursor.clone()), Some(Scope::Folder(day2.clone())));
    h.update(|r, _| r.toggle_open_folder(&trip));
    assert_eq!(h.read(|r| r.side_cursor.clone()), Some(Scope::Folder(trip.clone())));
    // day2 shown again (a drop of the same folder) opens trip again.
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    assert!(h.read(|r| r.open_folders.contains(&trip)), "the folders above it open again");
    // A row clicked while the sidebar has the keys takes the cursor.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    assert_eq!(h.read(|r| r.side_cursor.clone()), Some(Scope::Favorites));
    h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
    // Hidden with the mouse, the sidebar gives the arrows back to the tiles.
    h.update(|r, _| r.sidebar_visible = false);
    h.keys("right");
    assert_eq!(
        h.read(|r| (r.side_cursor.clone(), r.selected.is_some())),
        (Some(Scope::Folder(trip)), true),
        "Right selects a tile and leaves the hidden sidebar's cursor alone"
    );
}

#[gpui::test]
fn a_folder_sharing_a_row_puts_the_sidebar_cursor_on_that_row(cx: &mut TestAppContext) {
    use crate::db::Source;
    use crate::library::Index;
    use crate::library::tests::entry;
    use crate::media::Kind;
    let mut h = Harness::open(cx, true);
    let (s, year, trip) = (PathBuf::from("/s"), PathBuf::from("/s/2024"), PathBuf::from("/s/2024/trip"));
    h.update(|r, _| {
        let items = vec![
            entry(1, "/s/2024/trip/day1/1.jpg", Kind::Image, 1, 1),
            entry(2, "/s/2024/trip/day2/2.jpg", Kind::Image, 1, 1),
        ];
        let sources = vec![Source { id: 1, path: s.clone() }];
        r.lib.replace(sources.clone(), Index::build(&sources, items), vec![], vec![]);
        r.recompute_shown();
    });
    // 2024 holds only trip, so the row "2024/trip" stands for both. 2024
    // opened from the status bar puts the cursor there, not on the source.
    h.update(|r, cx| r.set_scope(Scope::Folder(year.clone()), cx));
    h.keys("tab");
    assert_eq!(h.read(|r| r.side_cursor.clone()), Some(Scope::Folder(trip)));
}

#[gpui::test]
fn stars_are_given_from_the_grid_and_the_player_and_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right ctrl-4");
    let (i, stars) = h.read(|r| (r.selected.unwrap(), r.lib.rating(r.selected.unwrap())));
    assert_eq!(stars, 4);
    // 2 stars stay out of "3 stars and up"; the 4 is listed first.
    h.keys("right ctrl-2 right ctrl-5");
    h.update(|r, cx| r.set_scope(Scope::Rated, cx));
    assert_eq!(h.read(|r| r.shown.iter().map(|&j| r.lib.rating(j)).collect::<Vec<_>>()), vec![5, 4]);
    // Plain digits still pick the panes; Ctrl+0 in the player takes the
    // stars away.
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    h.keys("ctrl-0");
    assert_eq!(h.read(|r| (r.lib.rating(i), r.split())), (0, 1));
    assert_eq!(h.read(|r| r.shown.len()), 1);
    // Saved: a fresh read of the database has them.
    let db = h.read(|r| r.db_path.clone());
    let saved = h.wait_for(|_| {
        let r = crate::db::ratings(&crate::db::open(&db).ok()?).ok()?;
        (r.len() == 2).then_some(r)
    });
    let mut stars: Vec<u8> = saved.expect("two files keep their stars").into_values().collect();
    stars.sort_unstable();
    assert_eq!(stars, vec![2, 5]);
}

/// Taking the shown picture out of the favorites it plays shows the next
/// one, and the next F acts on what is shown.
#[gpui::test]
fn unfavoriting_the_shown_picture_shows_the_next_favorite(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let find = |h: &mut Harness, n: &str| h.read(|r| r.lib.find(&r.lib.sources[0].path.join(n)).unwrap());
    let favs = [find(&mut h, "trip/img_0.jpg"), find(&mut h, "trip/img_1.jpg"), find(&mut h, "trip/img_2.jpg")];
    for i in favs {
        h.update(|r, cx| r.toggle_favorite(i, cx));
    }
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, _| r.select(favs[1]));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("f");
    assert_eq!(h.read(|r| r.panes[0].current()), Some(favs[2]), "on to the next favorite");
    assert!(h.wait_for(|r| (r.panes[0].shown == Some(favs[2])).then_some(())).is_some(), "and it is shown");
    h.keys("f");
    assert!(h.read(|r| r.lib.is_favorite(favs[0])), "F took out the shown picture, not another");
    assert!(!h.read(|r| r.lib.is_favorite(favs[2])));
}

/// A pane opened from the library keeps going through the library's list
/// when files come and go; when the shown file goes, the next one shows.
#[gpui::test]
fn a_pane_opened_from_the_library_keeps_its_list_when_files_change(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let first = h.read(|r| r.lib.find(&root.join("trip/img_2.jpg")).unwrap());
    h.update(|r, _| r.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    let before = h.read(|r| r.panes[0].items.len());
    // A new picture elsewhere, and the shown one deleted.
    picture(&root.join("pngs/shot_9.png"), 32, 32, 9);
    std::fs::remove_file(root.join("trip/img_2.jpg")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&root.join("pngs/shot_9.png"))).is_some());
    assert_eq!(h.read(|r| r.panes[0].items.len()), before - 1, "the same list less the deleted file");
    let cur = h.read(|r| r.panes[0].current());
    assert_eq!(h.name(cur), "img_3.jpg", "the next picture took its place");
    assert!(h.wait_for(|r| (r.panes[0].shown == cur).then_some(())).is_some(), "and shows");
}

/// The picture on screen written over by another under the same name: the
/// pane shows the new one after the rescan, not the one decoded before.
#[gpui::test]
fn a_picture_written_over_while_it_shows_is_shown_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let path = root.join("trip/img_2.jpg");
    let first = h.read(|r| r.lib.find(&path).unwrap());
    h.update(|r, _| r.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    assert_ne!(h.read(|r| r.panes[0].full), (77, 55));
    picture(&path, 77, 55, 200);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (r.panes[0].full == (77, 55) && r.panes[0].frame.is_some()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.panes[0].current()), h.read(|r| r.lib.find(&path)), "the same file");
}

/// A file in the grid written over by another under the same name: its tile
/// gets the new file's thumbnail after the rescan, not an empty tile.
#[gpui::test]
fn a_tile_written_over_gets_the_new_thumbnail(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let path = root.join("pngs/shot_0.png");
    let i = h.read(|r| r.lib.find(&path).unwrap());
    assert!(h.wait_for(|r| r.thumbs.get(i).map(|t| t.id)).is_some(), "the old thumbnail");
    let old = h.read(|r| r.thumbs.get(i).map(|t| t.id));
    picture(&path, 90, 30, 200);
    h.update(|r, cx| r.rescan(cx));
    let i = h.read(|r| r.lib.find(&path).unwrap());
    let new = h.wait_for(|r| r.thumbs.get(i).map(|t| t.id).filter(|s| Some(*s) != old));
    assert!(new.is_some(), "the tile shows the new file's thumbnail");
    assert_eq!(h.read(|r| r.thumbs.pending), 0);
}

/// A picture opened in private mode and written over after the mode ended:
/// shown again, it is still the one opened in private and stays out of the
/// session. The reload took the mode as it was then.
#[gpui::test]
fn regression_picture_reloaded_after_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let path = root.join("trip/img_2.jpg");
    let first = h.read(|r| r.lib.find(&path).unwrap());
    h.keys("ctrl-shift-n");
    h.update(|r, _| r.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.private));
    picture(&path, 77, 55, 200);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (r.panes[0].full == (77, 55) && r.panes[0].frame.is_some()).then_some(())).is_some());
    assert!(h.read(|r| r.session().panes[0].is_none()), "the picture opened in private is not recorded");
}

/// A picture opened in private mode and turned once private mode is off
/// (the turn shows it again) is still the one opened in private and stays
/// out of the session. Crop margins and other view changes reload the
/// same way.
#[gpui::test]
fn a_picture_opened_in_private_and_turned_after_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let first = h.read(|r| r.lib.find(&root.join("trip/img_2.jpg")).unwrap());
    h.keys("ctrl-shift-n");
    h.update(|r, _| r.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.private));
    h.update(|r, cx| r.turn_picture(0, 1, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.session().panes[0].is_none()), "the picture opened in private is not recorded");
    h.update(|r, cx| r.turn_picture(0, 3, cx));
}

/// A folder read in vertical scroll, opened in public, scrolled to another
/// picture in private mode: that picture stays out of the session once the
/// mode ends. Scrolling moved the pane on without noting the mode.
#[gpui::test]
fn regression_picture_scrolled_to_in_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    h.update(|r, cx| r.set_scope(Scope::Folder(root.join("trip")), cx));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let vertical = crate::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    assert!(h.wait_for(|r| r.strip_at(0).map(|_| ())).is_some(), "a column of pictures");
    let start = h.read(|r| r.panes[0].current());
    h.keys("ctrl-shift-n");
    for _ in 0..400 {
        if h.read(|r| r.panes[0].current()) != start {
            break;
        }
        h.update(|r, cx| r.scroll_strip(0, 20.0, cx));
    }
    assert_ne!(h.read(|r| r.panes[0].current()), start, "scrolled to another picture");
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.private));
    assert!(h.read(|r| r.session().panes[0].is_none()), "the picture reached in private is not recorded");
}

/// When a library folder empties while one of its pictures shows, the
/// library comes back instead of a pane left on "Loading" with nothing to load.
#[gpui::test]
fn the_library_shows_when_every_file_the_viewer_showed_is_gone(cx: &mut TestAppContext) {
    let dir = TempDir::new("viewer-file-gone");
    let outside = dir.0.join("Downloads");
    std::fs::create_dir_all(&outside).unwrap();
    let pic = outside.join("only.png");
    picture(&pic, 32, 32, 1);
    let mut h = Harness::open_in(cx, dir, vec![outside, pic.clone()]);
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    std::fs::remove_file(&pic).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (r.screen == Screen::Browse).then_some(())).is_some(), "back in the library");
}

/// A file deleted since the last scan is skipped at once when the viewer
/// reaches it, without waiting for a rescan to notice.
#[gpui::test]
fn the_viewer_skips_a_file_deleted_since_the_scan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let gone = h.read(|r| r.lib.find(&root.join("trip/img_4.jpg")).unwrap());
    let next = h.read(|r| r.lib.find(&root.join("trip/img_5.jpg")).unwrap());
    h.update(|r, cx| r.set_scope(Scope::Folder(root.join("trip")), cx));
    // Deleted and opened at once: the library still lists it, and no
    // rescan comes to tell.
    h.update(|r, cx| {
        r.hold_rescans = true;
        std::fs::remove_file(root.join("trip/img_4.jpg")).unwrap();
        r.play_in_pane(0, gone, cx);
    });
    let ok = h
        .wait_for(|r| {
            (r.panes[0].shown.and_then(|i| r.lib.path(i).map(PathBuf::from)) == Some(root.join("trip/img_5.jpg")))
                .then_some(())
        })
        .is_some();
    let st = h.read(|r| (r.panes[0].pos, r.panes[0].items.len(), r.panes[0].error.clone()));
    assert!(ok, "the next one shows: {st:?} next={next}");
    assert!(h.read(|r| r.panes[0].error.is_none()));
}

/// When the whole folder the viewer goes through is gone, the library
/// opens, here on the first screen, as the folder was only looked at and the
/// library is empty.
#[gpui::test]
fn the_library_opens_when_the_viewers_folder_is_gone(cx: &mut TestAppContext) {
    let dir = TempDir::new("folder-gone");
    let outside = dir.0.join("Downloads/set");
    std::fs::create_dir_all(&outside).unwrap();
    for k in 0..10u8 {
        picture(&outside.join(format!("p{k}.png")), 16, 16, k);
    }
    let mut h = Harness::open_in(cx, dir, vec![outside.join("p0.png")]);
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    h.update(|r, _| r.hold_rescans = true);
    std::fs::remove_dir_all(&outside).unwrap();
    // Far enough that nothing was decoded ahead.
    h.update(|r, cx| r.advance(0, 7, cx));
    assert!(h.wait_for(|r| (r.screen == Screen::Onboarding).then_some(())).is_some(), "back in the library");
}

/// The last session showed a file that has moved since: rosier opens on
/// the library, not on a viewer that can never load it.
#[gpui::test]
fn a_session_whose_file_moved_opens_the_library(cx: &mut TestAppContext) {
    let dir = TempDir::new("session-file-moved");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    picture(&src.join("a.png"), 32, 32, 1);
    let gone = src.join("moved.png");
    picture(&gone, 32, 32, 2);
    // The last run indexed both and showed moved.png, which has moved since.
    let db_path = dir.0.join("data/rosier.db");
    std::fs::create_dir_all(dir.0.join("data")).unwrap();
    {
        let mut conn = crate::db::open(&db_path).unwrap();
        crate::db::add_source(&conn, &src).unwrap();
        for s in crate::db::sources(&conn).unwrap() {
            crate::db::sync_source(&mut conn, &s).unwrap();
        }
    }
    std::fs::rename(&gone, dir.0.join("moved-away.png")).unwrap();
    std::fs::write(
        crate::session::file(&db_path),
        format!("player 1\npane-folder {}\nfile {}\n", src.display(), gone.display()),
    )
    .unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(h.wait_for(|r| (!r.indexing && r.restore.is_none()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
}

/// A session that names the panes' folders but no file (written by hand,
/// as the README recordings do) reopens the viewer: with no file listed,
/// none of them is gone.
#[gpui::test]
fn a_session_with_no_file_reopens_the_viewer(cx: &mut TestAppContext) {
    let dir = TempDir::new("session-no-file");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    picture(&src.join("a.png"), 32, 32, 1);
    let db_path = dir.0.join("data/rosier.db");
    std::fs::create_dir_all(dir.0.join("data")).unwrap();
    {
        let mut conn = crate::db::open(&db_path).unwrap();
        crate::db::add_source(&conn, &src).unwrap();
        for s in crate::db::sources(&conn).unwrap() {
            crate::db::sync_source(&mut conn, &s).unwrap();
        }
    }
    // As the library keeps it (canonical: /private/var on macOS, \\?\ on Windows).
    let folder = crate::media::canonical_or_original(&src);
    std::fs::write(crate::session::file(&db_path), format!("player 1\npane-folder {}\n", folder.display())).unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(h.wait_for(|r| (!r.indexing && r.restore.is_none()).then_some(())).is_some());
    h.settle();
    assert_eq!(h.read(|r| r.screen), Screen::Split);
}

/// 40 folders of 8 pictures: a grid and a sidebar both longer than the
/// window.
fn long_library(root: &Path) -> PathBuf {
    let lib = root.join("Long");
    for f in 0..40 {
        for k in 0..8 {
            picture(&lib.join(format!("f{f:02}/p{k}.png")), 16, 16, (f * 8 + k) as u8);
        }
    }
    lib
}

/// A picture in a hidden folder of the library (.thumbs) opened from the
/// file manager is only looked at, as one outside the library is: the
/// library's scan leaves hidden folders out, so put in the library it was
/// gone again after the scan, and the viewer moved off it.
#[gpui::test]
fn a_file_in_a_hidden_folder_of_the_library_is_looked_at(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let hidden = src.join(".thumbs/x.png");
    picture(&hidden, 20, 20, 5);
    let mut h = Harness::open_in(cx, dir, vec![src, hidden.clone()]);
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    h.settle();
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(hidden.canonicalize().unwrap()), "still shown after the scan");
}

/// A picture saved into a library folder a moment ago, dropped before the
/// library has seen it, opens at once, as one given on the command line
/// does. It waited for a rescan, which a drive without file events (a NAS)
/// never sends.
#[gpui::test]
fn a_new_file_in_a_library_folder_opens_when_dropped(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.indexing && !r.lib.entries.is_empty()).then_some(())).is_some());
    h.update(|r, _| r.hold_rescans = true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let new = root.join("trip/new.png");
    picture(&new, 24, 24, 3);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&new), None, cx));
    assert!(h.wait_frame(0), "it opens without a rescan");
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(new));
}

/// The grid sorted by date taken, scrolled down while the dates are read:
/// each batch of dates read sorts it again, and the view stays where it
/// is. It went back to the top 256 files at a time.
#[gpui::test]
fn sorting_again_keeps_the_grid_where_it_was_scrolled(cx: &mut TestAppContext) {
    let dir = TempDir::new("resort-scroll");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 12, offset_in_item: px(30.0) }));
    h.settle();
    let before = h.read(|r| r.scroll_top());
    assert!(before > 0.0);
    // What a batch of dates read does (`read_taken`).
    h.update(|r, _| r.reshow());
    h.settle();
    assert_eq!(h.read(|r| r.scroll_top()), before);
}

/// A rescan finishing while the grid is scrolled down (Page Down through
/// a folder still being read) leaves the view where it was; it used to
/// jump back to the top.
#[gpui::test]
fn a_rescan_keeps_the_grid_where_it_was_scrolled(cx: &mut TestAppContext) {
    let dir = TempDir::new("rescan-scroll");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib.clone()]);
    // As the library keeps it (canonical: /private/var on macOS, \\?\ on Windows).
    let root = h.read(|r| r.lib.sources[0].path.clone());
    h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 12, offset_in_item: px(30.0) }));
    h.settle();
    let before = h.read(|r| r.scroll_top());
    assert!(before > 0.0);
    picture(&lib.join("f39/p9.png"), 16, 16, 1);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&root.join("f39/p9.png"))).is_some());
    h.settle();
    assert_eq!(h.read(|r| r.scroll_top()), before);
}

/// End shows the last row even right after the grid was rebuilt, when the
/// list has drawn only the rows near the top.
#[gpui::test]
fn end_reaches_the_last_row_after_a_rebuild(cx: &mut TestAppContext) {
    let dir = TempDir::new("end-after-rebuild");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.rows_dirty = true);
    h.settle();
    h.keys("end");
    h.settle();
    let (top, row, rows, row_h, view) = h.read(|r| {
        let row = r.rows.row_of(r.selected.unwrap()).unwrap();
        (r.scroll_top(), row, r.rows.rows.len(), r.cell_w, f32::from(r.list.viewport_bounds().size.height))
    });
    assert_eq!(row, rows - 1);
    assert!(rows as f32 * row_h > view * 3.0, "a grid several screens long");
    assert!(top + view >= (row + 1) as f32 * row_h - 1.0, "the last row is on screen: top {top}, view {view}");
}

/// The rows past the screen are asked for after the ones on it: two
/// screens below, then one above, nearest first. The list draws those rows
/// only on its first frame after a rebuild, so they are worked out from
/// the row numbers; without it Page Down landed on empty tiles.
#[gpui::test]
fn the_rows_past_the_screen_are_asked_for_ahead(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-ahead");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 10, offset_in_item: px(0.0) }));
    h.settle();
    let wanted = h.update(|r, _| {
        // Nothing made yet, nothing drawn: only what lies ahead is asked for.
        drop(r.thumbs.clear());
        r.thumbs.begin_frame();
        r.want_rows_ahead();
        r.thumbs.wanted.iter().copied().collect::<Vec<_>>()
    });
    let (first, last, page) = h.read(|r| {
        let h = r.cell_w;
        ((r.scroll_top() / h).floor() as usize, ((r.scroll_top() + r.grid_h) / h).ceil() as usize, r.page_rows())
    });
    let rows: Vec<usize> = h.read(|r| wanted.iter().map(|&i| r.rows.row_of(i).unwrap()).collect());
    let mut expect: Vec<usize> = (last..last + 2 * page).collect();
    expect.extend((first - page..first).rev());
    let mut seen = rows;
    seen.dedup();
    assert_eq!(seen, expect, "below first, nearest first, then above");
}

/// While a tile on screen still waits for its thumbnail, nothing past the
/// screen is asked for: made alongside, the rows ahead slowed a folder's
/// first screen.
#[gpui::test]
fn the_rows_ahead_wait_for_the_screen(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-ahead-wait");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 10, offset_in_item: px(0.0) }));
    h.settle();
    let (on_screen, wanted) = h.update(|r, _| {
        drop(r.thumbs.clear());
        r.thumbs.begin_frame();
        let first = r.rows.rows[(r.scroll_top() / r.cell_w.max(1.0)).floor() as usize][0];
        r.thumbs.saw(first);
        r.want_rows_ahead();
        (first, r.thumbs.wanted.iter().copied().collect::<Vec<_>>())
    });
    assert_eq!(wanted, vec![on_screen], "only the tile on screen is asked for");
}

/// While the grid moves, the rows on its way are asked for though tiles on
/// screen still wait. So is the screen the last key moved to, not drawn yet.
/// With Page Down held, most tiles stayed empty though all had been made
/// before.
#[gpui::test]
fn a_moving_grid_asks_for_the_rows_on_its_way(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-moving");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    let mut asked = |from: usize, to: usize| {
        h.update(|r, _| {
            drop(r.thumbs.clear());
            for row in [from.midpoint(from * 2 - to), from] {
                r.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.0) });
                r.want_rows_ahead();
            }
            // The frame drawn is of the rows before the key.
            r.thumbs.begin_frame();
            r.thumbs.saw(r.rows.rows[from][0]);
            r.list.scroll_to(ListOffset { item_ix: to, offset_in_item: px(0.0) });
            r.want_rows_ahead();
            let mut rows: Vec<usize> = r.thumbs.wanted.iter().map(|&i| r.rows.row_of(i).unwrap()).collect();
            rows.dedup();
            let h = r.cell_w.max(1.0);
            let screen = to..((r.scroll_top() + r.grid_h) / h).ceil() as usize;
            (rows, screen)
        })
    };
    let (rows, screen) = asked(8, 12);
    let expect: Vec<usize> = std::iter::once(8).chain(screen).collect();
    assert_eq!(rows[..expect.len()], expect, "what was drawn, then the screen now");
    let ahead = &rows[expect.len()..];
    assert!(ahead.len() > 2, "{rows:?}");
    assert!(ahead.iter().copied().eq((expect[expect.len() - 1] + 1..).take(ahead.len())), "then down: {rows:?}");
    let (rows, screen) = asked(20, 12);
    let ahead = &rows[1 + screen.len()..];
    assert!(ahead.len() > 2 && ahead.iter().copied().eq((0..12).rev().take(ahead.len())), "or up: {rows:?}");
}

/// A frame takes every thumbnail made by the time it is drawn. Taken in turn
/// with the keys, they came in only once Page Down was let go.
#[gpui::test]
fn a_frame_takes_every_thumbnail_made_before_it(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-taken");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.settle();
    let sent = h.update(|r, _| {
        drop(r.thumbs.clear());
        let (side, epoch) = (r.thumbs.side(), r.thumbs.ask().epoch);
        // In place of the pool's, which something else takes from too.
        let (tx, rx) = async_channel::unbounded();
        r.thumbs_made = rx;
        for i in 0..40 {
            let image = crate::pixels::Bgra { width: 1, height: 1, pixels: vec![255; 4] };
            tx.try_send(crate::thumbpool::Done { i, side, epoch, image: Some(image) }).ok().unwrap();
        }
        tx
    });
    h.update(|_, cx| cx.notify());
    h.settle();
    assert!(sent.is_empty(), "{} left", sent.len());
    assert!(h.read(|r| (0..40).all(|i| r.thumbs.get(i).is_some())));
}

/// The sidebar keeps its scroll position across a visit to the viewer.
#[gpui::test]
fn the_sidebar_keeps_its_scroll_after_the_viewer(cx: &mut TestAppContext) {
    let dir = TempDir::new("sidebar-scroll");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    // Wheel down over the folder list.
    let at = point(px(80.0), px(300.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    for _ in 0..5 {
        h.cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
    }
    h.settle();
    let before = h.read(|r| r.sidebar_scroll.offset().y);
    assert!(before < px(0.0));
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    h.update(|r, cx| r.go_browse(None, cx));
    h.settle();
    assert_eq!(h.read(|r| r.sidebar_scroll.offset().y), before);
}

/// Settings changed while a file from outside the library is shown are
/// saved, and the panes from before stay for the next start. Before, a
/// run started from such a file saved nothing: the light scheme or tile
/// size chosen in it was lost.
#[gpui::test]
fn settings_changed_while_a_file_from_outside_shows_are_saved(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let before = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf)).unwrap();
    h.update(|r, _| r.save_session());
    let outside = h._dir.0.join("elsewhere/x.png");
    picture(&outside, 20, 20, 5);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&outside), None, cx));
    assert!(h.wait_for(|r| r.panes.iter().any(|p| r.looking_at(p)).then_some(())).is_some());
    h.update(|r, _| r.scheme_choice = Some(true));
    h.update(|r, _| r.save_session());
    let session = h.read(|r| crate::session::file(&r.db_path));
    let text = std::fs::read_to_string(&session).unwrap();
    assert!(text.lines().any(|l| l == "scheme light"), "{text}");
    assert!(text.contains(&*before.to_string_lossy()), "the pane from before stays: {text}");
    assert!(!text.contains("elsewhere"), "{text}");
}

/// The appearance button goes from following the system to light, to
/// dark and back, and the session keeps the choice. A light or dark choice
/// stays when the system turns light or dark.
#[gpui::test]
fn the_scheme_button_cycles_and_the_session_keeps_the_choice(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // Its place in the status bar depends on the width of the sort buttons' text.
    let button = |h: &mut Harness| h.read(|r| r.test_scheme_button.get()).expect("the button is drawn").center();
    let session = h.read(|r| crate::session::file(&r.db_path));
    let scheme_line =
        || std::fs::read_to_string(&session).unwrap().lines().find(|l| l.starts_with("scheme ")).map(str::to_owned);
    assert_eq!(h.read(|r| r.scheme_choice), None, "the system's until the button is pressed");
    let at = button(&mut h);
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.scheme_choice), Some(true), "light");
    h.update(|r, _| r.save_session());
    assert_eq!(scheme_line().as_deref(), Some("scheme light"));
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.scheme_choice), Some(true), "kept for the next start");
    h.update(|r, cx| r.system_scheme_changed(cx));
    h.settle();
    assert_eq!(h.read(|r| r.scheme_choice), Some(true), "kept when the system turns light or dark");
    let at = button(&mut h);
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.scheme_choice), Some(false), "dark");
    h.update(|r, _| r.save_session());
    assert_eq!(scheme_line().as_deref(), Some("scheme dark"));
    let at = button(&mut h);
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.scheme_choice), None, "back to the system's");
    h.update(|r, _| r.save_session());
    assert_eq!(scheme_line(), None);
}

/// A file hidden from the grid stays (dimmed) until the grid changes list,
/// then shows only in the hidden list, also after a restart; shown again
/// from there, it comes back to the library.
#[gpui::test]
fn files_hide_one_by_one_and_come_back_from_the_hidden_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let pic = root.join("trip/img_2.jpg");
    let i = h.read(|r| r.lib.find(&pic).unwrap());
    let all = h.read(|r| r.shown.len());
    let counts = |r: &Rosier| {
        (r.lib.source_counts[0].all, r.lib.side_folders[0].iter().find(|f| f.name == "trip").unwrap().count.all)
    };
    let before = h.read(counts);
    h.update(|r, cx| r.toggle_hidden(i, cx));
    h.settle();
    assert!(h.read(|r| r.lib.is_hidden(i)));
    assert_eq!(h.read(|r| r.shown.len()), all, "still in the grid until it changes list");
    assert_eq!(h.read(counts), (before.0 - 1, before.1 - 1), "the sidebar counts leave it out at once");
    // Another list, and back: gone from the library and from its folder.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    assert_eq!(h.read(|r| r.shown.len()), all - 1);
    assert!(!h.read(|r| r.shown.contains(&i)));
    h.update(|r, cx| r.set_scope(Scope::Folder(root.join("trip")), cx));
    assert!(!h.read(|r| r.shown.contains(&i)));
    // The viewer going through the folder skips it.
    let next = h.read(|r| r.lib.find(&root.join("trip/img_1.jpg")).unwrap());
    h.update(|r, cx| r.play_in_pane(0, next, cx));
    assert!(!h.read(|r| r.panes[0].items.contains(&i)));
    h.update(|r, cx| r.go_browse(None, cx));

    let mut h = h.restart(cx);
    let i = h.read(|r| r.lib.find(&pic).unwrap());
    assert!(h.read(|r| r.lib.is_hidden(i)), "kept across a restart");
    assert_eq!(h.read(counts), (before.0 - 1, before.1 - 1));
    h.update(|r, cx| r.set_scope(Scope::Hidden, cx));
    assert_eq!(h.read(|r| r.shown.clone()), vec![i]);
    // Shown again: it stays in the hidden list until that changes.
    h.update(|r, cx| r.toggle_hidden(i, cx));
    h.update(|r, _| r.recompute_shown());
    assert_eq!(h.read(|r| r.shown.clone()), vec![i]);
    assert!(!h.read(|r| r.lib.is_hidden(i)));
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    assert!(h.read(|r| r.shown.contains(&i)));
    assert_eq!(h.read(counts), before);
}

/// A hidden file opened from outside (a file manager) still opens, with
/// the rest of its folder.
#[gpui::test]
fn a_hidden_file_opened_from_outside_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let pic = root.join("trip/img_2.jpg");
    let i = h.read(|r| r.lib.find(&pic).unwrap());
    h.update(|r, cx| r.toggle_hidden(i, cx));
    // Gone from the lists once the grid has changed list.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.dropped(std::slice::from_ref(&pic), None, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].current()), Some(i));
    assert!(h.read(|r| r.panes[0].items.len()) > 1, "with its folder");
}

#[gpui::test]
fn favorites_toggle_from_the_grid_and_the_player(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right f");
    assert!(h.read(|r| r.lib.is_favorite(r.selected.unwrap())));
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    assert_eq!(h.read(|r| r.shown.len()), 1);
    // Open it: the pane plays the favorites.
    h.keys("enter");
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    assert_eq!(h.read(|r| r.panes[0].source.clone()), Some(crate::pane::PaneSource::Favorites));
    assert!(h.wait_frame(0));
    // Unfavorite from the player: the favorites list empties.
    h.keys("f");
    assert_eq!(h.read(|r| (r.shown.len(), r.panes[0].items.len())), (0, 0));
}

/// Opened from the favorites with only photos shown, the pane goes through
/// the favorite photos the grid lists: the favorite video added between
/// them does not come next, before or after the favorites change.
#[gpui::test]
fn favorites_opened_with_a_filter_keep_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let clip = root.join("clips/a.webm");
    std::fs::create_dir_all(clip.parent().unwrap()).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let video = h.wait_for(|r| r.lib.find(&clip)).unwrap();
    let find = |h: &mut Harness, name: &str| h.read(|r| r.lib.find(&root.join("trip").join(name)).unwrap());
    let (a, c) = (find(&mut h, "img_1.jpg"), find(&mut h, "img_3.jpg"));
    h.update(|r, cx| {
        for i in [a, video, c] {
            r.toggle_favorite(i, cx);
        }
        r.set_scope(Scope::Favorites, cx);
        r.kind = KindFilter::Photos;
        r.recompute_shown();
    });
    assert_eq!(h.read(|r| r.shown.clone()), vec![a, c]);
    h.update(|r, cx| r.open(a, cx));
    assert_eq!(h.read(|r| r.panes[0].items.clone()), vec![a, c], "the photos the grid lists");
    // Taking a favorite out keeps the filter; one put back comes last.
    h.update(|r, cx| r.toggle_favorite(c, cx));
    assert_eq!(h.read(|r| r.panes[0].items.clone()), vec![a]);
    h.update(|r, cx| r.toggle_favorite(c, cx));
    assert_eq!(h.read(|r| r.panes[0].items.clone()), vec![a, c]);
}

#[gpui::test]
fn opening_from_the_library_goes_through_its_tiles(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("trip/img_2.jpg")).unwrap());
    h.update(|r, _| r.select(first));
    h.keys("enter");
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    assert!(h.wait_frame(0));
    // What the library lists, in its order: every folder, not just trip/.
    let (items, shown, pos) = h.read(|r| (r.panes[0].items.clone(), r.shown.clone(), r.panes[0].pos));
    assert_eq!(items, shown);
    assert_eq!(items[pos], first);
    h.keys("right");
    assert!(h.wait_frame(0));
    let cur = h.read(|r| r.panes[0].current());
    assert_eq!(h.name(cur), "img_3.jpg");
    h.keys("left left");
    let cur = h.read(|r| r.panes[0].current());
    assert_eq!(h.name(cur), "img_1.jpg");
    // Slideshow controls.
    h.keys("space");
    assert!(h.read(|r| r.panes[0].slideshow && r.panes[0].playing()));
    h.keys("= = -");
    assert_eq!(h.read(|r| r.panes[0].interval.as_secs()), 6);
    h.keys("space");
    assert!(h.read(|r| !r.panes[0].playing()));
    // R goes round and round, in order, then shuffled.
    h.keys("s r r");
    assert!(h.read(|r| !r.panes[0].slideshow && r.panes[0].shuffle));
    // Volume keys are a video's: over a picture they leave it alone (a
    // video's steps of 5 are checked with the videos).
    h.keys("up up down");
    assert_eq!(h.read(|r| r.panes[0].volume), 80.0);
    // A due slide moves on with the clock.
    h.update(|r, cx| {
        let p = &mut r.panes[0];
        p.shuffle = false;
        p.play_pause();
        p.interval = Duration::ZERO;
        r.tick(cx);
    });
    assert!(h.wait_frame(0));
    // Zoom in and back to fit.
    h.update(|r, cx| r.zoom_pane(0, 2.0, (10.0, 10.0), cx));
    assert_eq!(h.read(|r| r.panes[0].zoom), 2.0);
    h.keys("0");
    assert_eq!(h.read(|r| r.panes[0].zoom), 1.0);
    h.keys("escape");
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    h.keys("escape");
    assert_eq!(h.read(|r| r.screen), Screen::Split, "Esc goes back to what is playing");
}

#[gpui::test]
fn split_layouts_and_picking_panes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    h.keys("4");
    assert_eq!(h.read(|r| (r.split(), r.panes.len(), r.focused)), (4, 4, 1), "focus moves to the first empty pane");
    h.keys("escape");
    assert_eq!(h.read(|r| r.picking_for), Some(1));
    h.keys("right enter");
    assert_eq!(h.read(|r| (r.screen, r.panes[1].source.is_some())), (Screen::Split, true));
    h.keys("tab");
    assert_eq!(h.read(|r| r.focused), 2);
    h.update(|r, cx| r.go_browse(Some(3), cx));
    h.keys("escape");
    assert_eq!(h.read(|r| (r.screen, r.picking_for)), (Screen::Split, None));
    h.keys("2");
    assert_eq!(h.read(|r| (r.split(), r.split_side)), (2, false));
    h.keys("2");
    assert!(h.read(|r| r.split_side), "2 again turns stacked into side by side");
    h.keys("1");
    assert_eq!(h.read(|r| (r.split(), r.panes.len(), r.focused)), (1, 1, 0));
}

#[cfg(feature = "devtools")]
#[gpui::test]
fn sharpening_an_empty_pane_leaves_it_settled(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    h.keys("4");
    assert!(h.read(|r| r.panes[1].source.is_none()));
    h.update(|r, cx| r.sharpen(1, 4000, cx));
    assert!(!h.read(|r| crate::optrace::sharpening(&r.panes[1])), "no picture, so nothing to wait for");
}

#[gpui::test]
fn help_sidebar_and_language(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("?");
    assert!(h.read(|r| r.show_help));
    // Only the library's keys over the library.
    let titles = |r: &Rosier| r.help_groups().into_iter().map(|(t, _)| t).collect::<Vec<_>>();
    assert_eq!(h.read(titles), vec![Some("help.browse")]);
    // The sheet keeps the keys: nothing behind it moves or gets stars.
    let before = h.read(|r| (r.selected, r.screen, r.sidebar_visible));
    h.keys("pagedown end right down ctrl-3 ctrl-b enter");
    assert_eq!(h.read(|r| (r.selected, r.screen, r.sidebar_visible)), before);
    assert!(h.read(|r| r.lib.ratings.is_empty()));
    h.keys("escape");
    assert!(h.read(|r| !r.show_help));
    h.keys("ctrl-b");
    assert!(h.read(|r| !r.sidebar_visible));
    h.keys("ctrl-b");
    h.update(|r, _| r.lang_menu = true);
    let ja = crate::i18n::LANGS.iter().position(|l| l.0 == "ja").unwrap();
    h.update(|r, cx| r.set_language(ja, cx));
    let saved = h._dir.0.join("data/lang");
    assert_eq!(std::fs::read_to_string(saved).unwrap(), "ja");
    assert!(h.read(|r| !r.lang_menu && !r.lang_system));
    // Following the system again forgets the choice.
    h.update(|r, cx| r.follow_system_language(cx));
    assert!(!h._dir.0.join("data/lang").exists());
    assert!(h.read(|r| r.lang_system));
    assert_eq!(crate::i18n::current(), crate::i18n::system_language());
    h.update(|r, cx| r.set_language(0, cx));
}

#[gpui::test]
fn hiding_and_removing_folders(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pngs = h.read(|r| r.lib.sources[0].path.join("pngs"));
    h.update(|r, cx| r.set_scope(Scope::Folder(pngs.clone()), cx));
    h.update(|r, cx| r.set_hidden(pngs.clone(), true, cx));
    assert_eq!(h.read(|r| (r.lib.entries.len(), r.scope.clone())), (8, Scope::All));
    assert_eq!(h.read(|r| r.lib.excluded.clone()), vec![pngs.clone()]);
    h.update(|r, cx| r.set_hidden(pngs, false, cx));
    assert_eq!(h.read(|r| r.lib.entries.len()), 11);
    let id = h.read(|r| r.lib.sources[0].id);
    // The folder's × asks first. Esc keeps the folder, and the keys pressed
    // while the dialog is open do nothing behind it.
    h.update(|r, _| r.confirm_remove = Some(id));
    let selected = h.read(|r| r.selected);
    h.keys("right end escape");
    assert_eq!(h.read(|r| (r.confirm_remove, r.selected, r.lib.sources.len())), (None, selected, 1));
    // Enter removes it.
    h.update(|r, _| r.confirm_remove = Some(id));
    h.keys("enter");
    assert_eq!(h.read(|r| r.confirm_remove), None);
    assert!(h.wait_for(|r| r.lib.sources.is_empty().then_some(())).is_some());
    assert_eq!(h.read(|r| (r.lib.entries.len(), r.screen)), (0, Screen::Browse));
}

/// A folder that goes away (a drive taken out) is marked in the sidebar and
/// named in a note, and the mark goes when it is back.
#[gpui::test]
fn a_missing_folder_is_marked_until_it_is_back(cx: &mut TestAppContext) {
    use crate::library::SourceIssue;
    let mut h = Harness::open(cx, true);
    let (id, src) = h.read(|r| (r.lib.sources[0].id, r.lib.sources[0].path.clone()));
    let away = src.with_file_name("Pictures-away");
    std::fs::rename(&src, &away).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let issue = h.wait_for(|r| r.lib.source_issues.get(&id).copied());
    assert_eq!(issue, Some(SourceIssue::Missing));
    let note = h.read(|r| r.sync_note.clone()).unwrap_or_default();
    assert!(note.contains("Pictures"), "{note}");
    std::fs::rename(&away, &src).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.source_issues.is_empty().then_some(())).is_some());
    assert_eq!(h.read(|r| r.lib.entries.len()), 11);
}

/// Scrolled away from the selection with the wheel, the keys go on from the
/// tiles in view instead of jumping back to it.
#[gpui::test]
fn keys_go_on_from_the_tiles_in_view(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // Big tiles in a small window: a row or two at a time.
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    h.update(|r, _| r.resize_tiles(10.0, 0.0, 0.0));
    h.settle();
    h.keys("home");
    let first = h.read(|r| r.selected);
    let at = point(px(600.0), px(300.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    for _ in 0..20 {
        h.cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        h.settle();
    }
    let in_view = h.read(|r| r.thumbs.visible.clone());
    assert!(!in_view.contains(&first.unwrap()), "scrolled away from the selection");
    // Ctrl+F is not F. It goes to the search box and leaves the selection
    // where it is, and Esc on the empty box comes back.
    h.keys("ctrl-f escape");
    assert_eq!(h.read(|r| r.selected), first);
    // An arrow first selects a tile in view.
    h.keys("down");
    let sel = h.read(|r| r.selected.unwrap());
    assert!(in_view.contains(&sel), "{sel} not among {in_view:?}");
    // Back to the top, then away again: Page Up goes on from the view, not
    // from the last tile selected at the top.
    h.keys("home");
    for _ in 0..20 {
        h.cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        h.settle();
    }
    h.keys("pagedown");
    let row = |r: &Rosier| r.rows.row_of(r.selected.unwrap());
    assert!(h.read(row) > Some(1), "{:?}", h.read(row));
}

/// Page Down and Up move the view with the selection: the selected tile
/// stays at the same height on screen until an end of the list stops the
/// view.
#[gpui::test]
fn paging_keeps_the_selection_where_it_is_on_screen(cx: &mut TestAppContext) {
    let dir = TempDir::new("paging");
    let src = dir.0.join("Pictures");
    for i in 0..150u8 {
        picture(&src.join(format!("p{i:03}.png")), 16, 16, i);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.settle();
    let page = h.read(|r| r.page_rows());
    let rows = h.read(|r| r.rows.rows.len());
    assert!(rows > page * 3, "{rows} rows, {page} a page");
    h.keys("home down");
    h.settle();
    let on_screen = |r: &Rosier| {
        let row = r.rows.row_of(r.selected.unwrap()).unwrap();
        row as f32 * r.cell_w.max(1.0) - r.scroll_top()
    };
    let y = h.read(on_screen);
    h.keys("pagedown");
    h.settle();
    assert_eq!(h.read(|r| r.rows.row_of(r.selected.unwrap())), Some(1 + page));
    assert_eq!(h.read(on_screen), y, "Page Down keeps the selection's height");
    h.keys("pagedown pageup");
    h.settle();
    assert_eq!(h.read(on_screen), y, "and Page Up too");
    // Back where it started; then at the top the view cannot move up, but
    // the selection does.
    h.keys("pageup");
    h.settle();
    assert_eq!(h.read(|r| (r.rows.row_of(r.selected.unwrap()), r.scroll_top())), (Some(1), 0.0));
    h.keys("pageup");
    h.settle();
    assert_eq!(h.read(|r| r.rows.row_of(r.selected.unwrap())), Some(0));
    assert_eq!(h.read(|r| r.scroll_top()), 0.0);
    // The arrows still scroll only to reveal.
    h.keys("down");
    h.settle();
    assert_eq!(h.read(|r| r.scroll_top()), 0.0);
}

/// Ctrl+0 takes the stars away and says so, by name: in the library's
/// status bar, and over the pane in the viewer.
#[gpui::test]
fn ctrl_0_says_it_took_the_stars_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right");
    let i = h.read(|r| r.selected.unwrap());
    let name = h.read(|r| r.lib.path(i).unwrap().file_name().unwrap().to_string_lossy().into_owned());
    let said = crate::i18n::tf("note.unrated", &[("name", name)]);
    h.update(|r, _| r.sync_note = None);
    h.keys("ctrl-0");
    assert_eq!(h.read(|r| r.sync_note.clone()), None, "no stars to take off: nothing said");
    h.keys("ctrl-3 ctrl-0");
    assert_eq!(h.read(|r| r.lib.rating(i)), 0);
    assert_eq!(h.read(|r| r.sync_note.clone()), Some(said.clone()));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-2 ctrl-0");
    assert_eq!(h.read(|r| r.lib.rating(i)), 0);
    assert_eq!(h.read(|r| r.note_over(0)), Some(said));
}

/// The picture in picture window takes Space, Left and Right for the
/// focused pane.
#[gpui::test]
fn picture_in_picture_takes_space_and_the_arrows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let at = h.read(|r| r.panes[0].pos);
    assert!(h.update(|r, cx| r.pip_key("right", cx)));
    assert_eq!(h.read(|r| r.panes[0].pos), at + 1);
    assert!(h.update(|r, cx| r.pip_key("left", cx)));
    assert_eq!(h.read(|r| r.panes[0].pos), at);
    let playing = h.read(|r| r.panes[0].playing());
    assert!(h.update(|r, cx| r.pip_key("space", cx)));
    assert_ne!(h.read(|r| r.panes[0].playing()), playing);
    assert!(!h.update(|r, cx| r.pip_key("x", cx)));
}

/// Stars, favorites and hidden files are saved in the order given: quick
/// changes of mind end with the last one in the database.
#[gpui::test]
fn quick_changes_are_saved_in_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right");
    let i = h.read(|r| r.selected.unwrap());
    let id = h.read(|r| r.lib.entries[i].id);
    // All in one go, before anything runs in the background.
    h.update(|r, cx| {
        for stars in [3, 5, 1, 4, 2, 5] {
            r.set_rating(i, stars, cx);
        }
        for _ in 0..3 {
            r.toggle_favorite(i, cx);
        }
        for _ in 0..3 {
            r.toggle_hidden(i, cx);
        }
    });
    let db = h.read(|r| r.db_path.clone());
    let saved = h.wait_for(|_| {
        let conn = crate::db::open(&db).ok()?;
        let stars = crate::db::ratings(&conn).ok()?.get(&id).copied();
        let fav = crate::db::favorites(&conn).ok()?.contains(&id);
        let hidden = crate::db::hidden_items(&conn).ok()?.contains(&id);
        (stars == Some(5) && fav && hidden).then_some(())
    });
    assert!(saved.is_some(), "the last stars (5), favorite and hidden (each toggled three times: on) are saved");
    // A save that fails says so, in the library and over the viewer.
    h.update(|r, _| r.save(crate::app::Mark::Rating(i64::MAX, 3)));
    assert!(h.wait_for(|r| r.save_error.clone()).is_some());
    assert!(h.read(|r| r.sync_note.is_some()));
}

/// A file the viewer cannot show says why: here its contents cannot be read.
#[gpui::test]
fn a_file_that_cannot_be_opened_says_why(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // From a picture that shows to the broken one: the reason and its name.
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let broken = h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with("broken.jpg"))).unwrap();
    h.update(|r, cx| r.play_in_pane(0, broken, cx));
    let error = h.wait_for(|r| r.panes[0].error.clone()).unwrap();
    assert_eq!((error.reason, error.name.as_deref()), ("pane.reason_format", Some("broken.jpg")));
    // Gone and unreadable files are told apart.
    let dir = h._dir.0.clone();
    assert_eq!(crate::viewer::cannot_open(&dir.join("nothing.jpg")).reason, "pane.reason_missing");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.join("locked.jpg");
        std::fs::write(&locked, b"x").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads anything; the check only means something without it.
        if std::fs::File::open(&locked).is_err() {
            assert_eq!(crate::viewer::cannot_open(&locked).reason, "pane.reason_permission");
        }
    }
}

/// A picture opened while it is still being copied in says it cannot be
/// shown. Once the copy is done it shows, with nothing pressed.
#[gpui::test]
fn a_picture_opened_half_copied_shows_once_it_is_whole(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.lib.sources[0].path.join("broken.jpg"));
    let i = h.wait_for(|r| r.lib.find(&path).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_for(|r| r.panes[0].error.is_some().then_some(())).is_some());
    picture(&path, 77, 55, 200);
    h.update(|r, cx| r.rescan(cx));
    let shown = h.wait_for(|r| {
        let p = &r.panes[0];
        (p.full == (77, 55) && p.frame.is_some() && p.error.is_none()).then_some(())
    });
    assert!(shown.is_some(), "the whole picture shows");
}

/// A video that stops playing with an error: the slideshow says so for its
/// interval and goes on to the next file.
#[gpui::test]
fn a_slideshow_goes_on_after_a_video_that_fails(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clip = h.read(|r| r.lib.sources[0].path.join("trip/a_clip.mp4"));
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4"), &clip).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&clip).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, i, cx);
        let p = &mut r.panes[0];
        assert!(p.video.is_some());
        p.slideshow = true;
        p.interval = Duration::from_secs(3600);
        let playing = p.generation;
        r.on_video(0, playing, crate::video::Msg::Failed, cx);
        let p = &mut r.panes[0];
        assert_eq!(p.error.as_ref().and_then(|e| e.name.as_deref()), Some("a_clip.mp4"));
        assert!(!p.slide_due(), "the error stays for the interval");
        p.interval = Duration::ZERO;
        r.tick(cx);
        assert_ne!(r.panes[0].current(), Some(i), "then the next file");
    });
}

/// Stars and favorites given in the viewer go to the picture on screen: right
/// after a step, while the next picture is still loading, they wait; and a
/// slideshow's time for a picture starts when it shows.
#[gpui::test]
fn marks_and_slideshow_wait_for_the_picture_to_show(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.shown[1]);
    h.update(|r, cx| r.play_in_pane(0, first, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.mark_target(0)), h.read(|r| r.panes[0].current()));
    // A jump far away, in one go: the picture before is still on screen.
    let (target, pending) = h.update(|r, cx| {
        let far = r.panes[0].items.len() / 2 + 2;
        r.panes[0].jump(far);
        r.load_current(0, cx);
        r.panes[0].slideshow = true;
        r.panes[0].shown_at = std::time::Instant::now() - std::time::Duration::from_secs(60);
        let due = r.panes[0].slide_due() && r.mark_ready(0);
        (r.mark_target(0), (r.panes[0].on_screen(), due))
    });
    assert!(!pending.0, "far from the first picture, the next one is not decoded ahead");
    assert_eq!(target, None, "no file to mark while the next one loads");
    assert!(!pending.1, "the slideshow waits for it");
    // Once it shows, it is the target.
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(h.read(|r| r.mark_target(0)), h.read(|r| r.panes[0].current()));
}

/// Taking a file out of the favorites (or stars below three) while that list
/// shows selects the file that took its place, not the first; Ctrl+F is not F.
#[gpui::test]
fn unmarking_in_a_filtered_list_keeps_the_place(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let some: Vec<usize> = h.read(|r| {
        r.shown.iter().copied().filter(|&i| !r.lib.entries[i].path.ends_with("broken.jpg")).take(5).collect()
    });
    for &i in &some {
        h.update(|r, cx| r.toggle_favorite(i, cx));
    }
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    assert_eq!(h.read(|r| r.shown.len()), 5);
    // Ctrl+F (the search box) does not touch the heart.
    h.keys("home ctrl-f escape");
    assert_eq!(h.read(|r| r.shown.len()), 5);
    // The middle one goes: the one after it is selected.
    h.keys("home right right");
    let after = h.read(|r| r.shown[3]);
    h.keys("f");
    assert_eq!(h.read(|r| (r.shown.len(), r.selected)), (4, Some(after)));
    // The last one goes: the one before it.
    h.keys("end");
    let before = h.read(|r| r.shown[2]);
    h.keys("f");
    assert_eq!(h.read(|r| (r.shown.len(), r.selected)), (3, Some(before)));
    // Down to none: no selection.
    h.keys("f f f");
    assert_eq!(h.read(|r| (r.shown.len(), r.selected)), (0, None));
}

/// From a split back to one pane, the pane being looked at stays, with its
/// view, and a picture it was still loading arrives in it.
#[gpui::test]
fn one_pane_keeps_the_focused_one(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let (a, b) = h.read(|r| {
        (r.lib.find(&src.join("trip/img_1.jpg")).unwrap(), r.lib.find(&src.join("pngs/shot_1.png")).unwrap())
    });
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, b, cx);
    });
    assert!(h.wait_frame(0) && h.wait_frame(1));
    h.update(|r, cx| {
        r.set_focus(1);
        r.zoom_pane(1, 2.0, (10.0, 0.0), cx);
    });
    let view = h.read(|r| (r.panes[1].zoom, r.panes[1].pan));
    h.keys("1");
    assert_eq!(h.read(|r| (r.panes.len(), r.focused, r.panes[0].current())), (1, 0, Some(b)));
    assert_eq!(h.read(|r| (r.panes[0].zoom, r.panes[0].pan)), view);
    // Again, with the second pane still loading its next picture.
    h.keys("2");
    h.update(|r, cx| r.play_in_pane(1, a, cx));
    assert!(h.wait_frame(1));
    let generation = h.update(|r, cx| {
        r.set_focus(1);
        let far = r.panes[1].items.len() / 2 + 2;
        r.panes[1].jump(far);
        r.load_current(1, cx);
        let g = r.panes[1].generation;
        r.set_split(1, cx);
        g
    });
    assert_eq!(h.read(|r| r.panes[0].generation), generation);
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some(), "the picture arrives in the pane kept");
}

#[gpui::test]
fn ctrl_wheel_resizes_tiles_around_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let before = h.read(|r| r.tile_size);
    h.update(|r, _| r.resize_tiles(1.08, 10.0, 10.0));
    assert!(h.read(|r| r.tile_size) > before);
    h.update(|r, _| r.resize_tiles(0.01, 10.0, 10.0));
    assert_eq!(h.read(|r| r.tile_size), crate::theme::TILE_MIN);
}

#[gpui::test]
fn wheel_over_a_picture_moves_on_and_ctrl_wheel_zooms(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let first = h.read(|r| r.panes[0].current());
    let at = point(px(200.0), px(200.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    let wheel = |y: f32, modifiers| gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(point(0.0, y)),
        modifiers,
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    };
    // Down: the next item; up: back again.
    h.cx.simulate_event(wheel(-1.0, Modifiers::none()));
    h.settle();
    assert_ne!(h.read(|r| r.panes[0].current()), first);
    h.cx.simulate_event(wheel(1.0, Modifiers::none()));
    h.settle();
    assert_eq!(h.read(|r| r.panes[0].current()), first);
    assert!(h.wait_frame(0));
    // Ctrl + wheel zooms and stays on the same item.
    let zoom = h.read(|r| r.panes[0].zoom);
    h.cx.simulate_event(wheel(1.0, shortcut_mods()));
    h.settle();
    assert!(h.read(|r| r.panes[0].zoom) > zoom);
    assert_eq!(h.read(|r| r.panes[0].current()), first);
    // Zoomed with the pointer at the pane's center, the center stays put:
    // the pointer is in window coordinates, below rosier's title bar.
    h.update(|r, _| r.panes[0].reset_view());
    let ((x, y, w, hgt), titlebar) = h.read(|r| (r.panes[0].rect, r.titlebar_h));
    let center = point(px(x + w / 2.0), px(titlebar + y + hgt / 2.0));
    h.cx.simulate_mouse_move(center, None, Modifiers::none());
    h.cx.simulate_event(gpui::ScrollEvent { position: center, ..wheel(1.0, shortcut_mods()) });
    h.settle();
    assert_eq!(h.read(|r| r.panes[0].pan), (0.0, 0.0));
}

/// In a split, the wheel over a pane makes it the focused one: the arrows
/// pressed next move that pane, not the one focused before.
#[gpui::test]
fn the_wheel_focuses_the_pane_it_moves(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    assert!(h.wait_frame(0));
    let second = h.read(|r| r.shown[2]);
    h.update(|r, cx| r.play_in_pane(1, second, cx));
    assert!(h.wait_frame(1));
    h.update(|r, _| r.set_focus(0));
    let (x, y, w, hgt) = h.read(|r| r.panes[1].rect);
    let at = point(px(x + w / 2.0), px(y + hgt / 2.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    let before = h.read(|r| (r.panes[0].current(), r.panes[1].current()));
    h.cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(point(0.0, -1.0)),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    h.settle();
    assert_eq!(h.read(|r| r.focused), 1);
    let wheeled = h.read(|r| (r.panes[0].current(), r.panes[1].current()));
    assert_eq!(wheeled.0, before.0);
    assert_ne!(wheeled.1, before.1);
    h.keys("right");
    assert_eq!(h.read(|r| r.panes[0].current()), before.0, "the arrow moves the wheeled pane");
}

#[gpui::test]
fn a_comic_archive_reads_as_a_book_two_pages_at_a_time(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // Five tall pages: the cover alone, then 2-3, then 4-5.
    let page = |v: u8| png(60, 90, v);
    let path = dir.join("vol1.cbz");
    comic(&path, (1..=5).map(|k| page(k * 40)));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| (r.panes[0].page, r.panes[0].layout)), (0, Some(crate::book::Layout::default())));
    assert_eq!(h.read(|r| r.panes[0].full), (60, 90), "the cover alone");
    let frame = |h: &mut Harness| {
        h.read(|r| r.panes[0].frame.as_ref().map(|f| (i32::from(f.size(0).width), i32::from(f.size(0).height))))
    };
    let cover = frame(&mut h);
    // Read right to left (the default): Left turns to the next page.
    h.keys("left");
    assert_eq!(h.wait_for(|r| (frame_changed(r, cover)).then_some(r.panes[0].page)), Some(1));
    assert_eq!(h.read(|r| r.panes[0].full), (120, 90), "pages 2 and 3 side by side");
    // The next spread (4-5) is decoded ahead and shows at once.
    assert!(h.wait_for(|r| (!r.panes[0].book_ready.is_empty()).then_some(())).is_some());
    h.keys("left");
    assert_eq!(h.read(|r| (r.panes[0].page, r.panes[0].book_ready.is_empty())), (3, true));
    assert_eq!(h.read(|r| r.panes[0].full), (120, 90));
    // Right goes back, and Page Down on whatever the direction.
    h.keys("right");
    assert_eq!(h.read(|r| r.panes[0].page), 1);
    // Going back, the cover is decoded ahead, and 4-5 for turning round.
    assert!(h.wait_for(|r| (r.panes[0].book_ready.len() == 2).then_some(())).is_some());
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.panes[0].page), 3);
    h.keys("right");
    // B: one page at a time, remembered for this book.
    h.keys("b");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].layout.map(|l| l.spread)), Some(false));
    h.keys("left");
    assert_eq!(h.read(|r| r.panes[0].page), 2);
    assert_eq!(h.read(|r| r.lib.layouts.get(&path).map(|l| l.spread)), Some(false));
    // The tile knows how many pages the book has.
    assert_eq!(h.wait_for(|r| r.lib.find(&path).and_then(|i| r.lib.duration(i))), Some(5.0));
}

/// A one-pixel page.
const PAGE: &[u8] = b"P5\n1 1\n255\n\x80";

/// Counted once and kept: each start does not open every book again, which
/// kept their drives from being ejected.
#[gpui::test]
fn a_book_page_count_is_kept_in_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kept.cbz");
    crate::book::tests::zip_of(&path, &[("01.pgm", PAGE), ("02.pgm", PAGE), ("03.pgm", PAGE)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert_eq!(h.wait_for(|r| r.lib.find(&path).and_then(|i| r.lib.duration(i))), Some(3.0));
    let (db_path, id) = h.read(|r| (r.db_path.clone(), r.lib.find(&path).map(|i| r.lib.entries[i].id).unwrap()));
    let kept = crate::db::watch(&crate::db::open(&db_path).unwrap()).unwrap();
    assert_eq!(kept.get(&id).and_then(|w| w.duration), Some(3.0));
}

/// A folder dropped in private mode is marked in the database before
/// rosier quits, so a crash cannot leave it in the library for good.
#[gpui::test]
fn a_folder_dropped_in_private_mode_is_marked_at_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    picture(&secret.join("a.png"), 8, 8, 1);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.dropped(std::slice::from_ref(&secret), None, cx));
    assert!(h.wait_for(|r| (r.lib.sources.len() == 2 && !r.indexing).then_some(())).is_some());
    let root = h.read(|r| r.lib.sources[1].path.clone());
    let db = h.read(|r| r.db_path.clone());
    let conn = crate::db::open(&db).unwrap();
    // What the next start does after a crash.
    crate::db::forget_private_sources(&conn).unwrap();
    assert!(crate::db::sources(&conn).unwrap().iter().all(|s| s.path != root), "forgotten");
}

/// In private mode the tile shows the count, but the library keeps no
/// record of the books looked at.
#[gpui::test]
fn a_book_counted_in_private_mode_is_not_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.toggle_private(cx));
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("private.cbz");
    crate::book::tests::zip_of(&path, &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert_eq!(h.wait_for(|r| r.lib.find(&path).and_then(|i| r.lib.duration(i))), Some(2.0));
    let (db_path, id) = h.read(|r| (r.db_path.clone(), r.lib.find(&path).map(|i| r.lib.entries[i].id).unwrap()));
    let kept = crate::db::watch(&crate::db::open(&db_path).unwrap()).unwrap();
    assert_eq!(kept.get(&id).and_then(|w| w.duration), None);
}

/// Page counts are read for the books on screen, not the whole library.
#[gpui::test]
fn only_books_on_screen_are_counted(cx: &mut TestAppContext) {
    let dir = TempDir::new("books");
    let src = dir.0.join("Books");
    std::fs::create_dir_all(&src).unwrap();
    for k in 0..150 {
        crate::book::tests::zip_of(&src.join(format!("b{k:03}.cbz")), &[("01.pgm", PAGE)]);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let counted =
        |r: &Rosier| -> Vec<usize> { (0..r.lib.entries.len()).filter(|&i| r.lib.duration(i).is_some()).collect() };
    let shown = h.wait_for(|r| {
        let shown: Vec<usize> = r.thumbs.visible.iter().copied().collect();
        (!shown.is_empty() && shown.iter().all(|&i| r.lib.duration(i).is_some())).then_some(shown)
    });
    let shown = shown.expect("the books on screen get their page count");
    let counted = h.read(counted);
    assert!(counted.len() < 150, "{} of 150 counted", counted.len());
    assert!(counted.iter().all(|i| shown.contains(i)), "only books on screen are counted");
}

/// A wide page (a spread scanned as one) stands alone, the pages after it
/// pair from the next one on, and Shift+B moves the pairs by a page.
#[gpui::test]
fn a_wide_page_stands_alone_and_shift_b_moves_the_pairs(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |w: u32| png(w, 90, 90);
    // 0 | 1-2 | 3 (wide) | 4-5 | 6.
    let path = dir.join("vol.cbz");
    comic(&path, (1..=7).map(|k| page(if k == 4 { 120 } else { 60 })));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].wide.to_vec()), vec![false, false, false, true, false, false, false]);
    let shown = |h: &mut Harness| h.read(|r| r.book_view(0).map(|v| v.0.len())).unwrap_or(0);
    h.keys("left");
    assert_eq!((h.read(|r| r.panes[0].page), shown(&mut h)), (1, 2));
    h.keys("left");
    assert_eq!((h.read(|r| r.panes[0].page), shown(&mut h)), (3, 1), "the wide page alone");
    h.keys("left");
    assert_eq!((h.read(|r| r.panes[0].page), shown(&mut h)), (4, 2), "4-5 after it, not 4 alone");
    // Shift+B on 4-5: 4 alone, then 5-6.
    h.keys("shift-b");
    assert_eq!((h.read(|r| r.panes[0].page), shown(&mut h)), (4, 1));
    assert_eq!(h.read(|r| r.lib.shifts.get(&path).map(|s| s.pages.iter().copied().collect::<Vec<_>>())), Some(vec![4]));
    h.keys("left");
    assert_eq!((h.read(|r| r.panes[0].page), shown(&mut h)), (5, 2));
    // Again on page 4: paired again with 5.
    h.keys("right");
    h.keys("shift-b");
    assert_eq!((h.read(|r| r.panes[0].page), shown(&mut h)), (4, 2));
    assert!(h.read(|r| !r.book_shifted(0)));
    // The wide page on screen: Shift+B sets the page after it alone.
    h.keys("right");
    h.keys("shift-b");
    assert_eq!(h.read(|r| r.lib.shifts.get(&path).map(|s| s.pages.iter().copied().collect::<Vec<_>>())), Some(vec![4]));
    // Kept in the library database for this file.
    let db = h.read(|r| r.db_path.clone());
    let saved = h.wait_for(|_| {
        let conn = crate::db::open(&db).ok()?;
        crate::db::shifts(&conn).ok()?.get(&path).filter(|s| s.pages.contains(&4)).map(|_| ())
    });
    assert_eq!(saved, Some(()));
    // In a column of spreads: the cover alone, then pages side by side.
    let column = crate::book::Layout { spread: true, rtl: true, vertical: true, cover: true };
    h.update(|r, _| r.panes[0].page = 0);
    h.update(|r, cx| r.set_layout(0, Some(column), cx));
    let rows = h.read(|r| {
        let alone = r.alone(0);
        let rows = column.rows_in(7, &alone);
        rows.iter().map(|&s| column.row_pages_in(s, 7, &alone)).collect::<Vec<_>>()
    });
    assert_eq!(rows, vec![vec![0], vec![2, 1], vec![3], vec![4], vec![6, 5]], "page 4 still set alone");
}

/// Shift+B on a wide page among wide pages moves the first pair after
/// them, and a second pane on the same book follows at once.
#[gpui::test]
fn shift_b_past_wide_pages_moves_the_next_pair_in_both_panes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |w: u32| png(w, 90, 90);
    // 0 | 1 (wide) | 2 (wide) | 3-4 | 5.
    let path = dir.join("vol.cbz");
    comic(&path, (1..=6).map(|k| page(if k == 2 || k == 3 { 120 } else { 60 })));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.set_split(2, cx));
    for ix in 0..2 {
        h.update(|r, cx| r.play_in_pane(ix, i, cx));
        assert!(h.wait_frame(ix));
    }
    h.update(|r, _| r.set_focus(0));
    // Pane 0 on the first wide page, pane 1 on 3-4.
    h.update(|r, cx| r.advance(0, 1, cx));
    h.update(|r, cx| r.advance(1, 3, cx));
    assert_eq!(h.read(|r| (r.panes[0].page, r.panes[1].page)), (1, 3));
    assert_eq!(h.read(|r| r.book_view(1).map(|v| v.0.len())), Some(2));
    h.keys("shift-b");
    assert_eq!(h.read(|r| r.lib.shifts.get(&path).map(|s| s.pages.iter().copied().collect::<Vec<_>>())), Some(vec![3]));
    assert_eq!(h.read(|r| (r.panes[1].page, r.book_view(1).map(|v| v.0.len()))), (3, Some(1)), "pane 1: 3 alone");
}

/// D right after a jump, while the spread before still shows, marks
/// nothing: the pages jumped to have not been seen.
#[gpui::test]
fn d_marks_no_page_before_it_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 90);
    let names: Vec<String> = (1..=30).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    let path = dir.join("long.cbz");
    crate::book::tests::zip_of(&path, &files);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.go_to_page(0, 21, cx);
        r.toggle_bookmark(0, cx);
    });
    assert!(h.read(|r| r.lib.bookmarks.get(&path).is_none_or(|m| m.is_empty())), "nothing marked");
    // Once it shows, D marks it.
    assert!(h.wait_frame(0));
    h.keys("d");
    assert!(h.read(|r| r.lib.bookmarks.get(&path).is_some_and(|m| !m.is_empty())));
}

/// D bookmarks the page on screen; the list goes back to it and takes it
/// away, and the bookmark is kept in the database.
#[gpui::test]
fn d_bookmarks_a_page_and_the_list_goes_back_to_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 90);
    let names: Vec<String> = (1..=6).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    let path = dir.join("vol.cbz");
    crate::book::tests::zip_of(&path, &files);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // 0 | 1-2 | 3-4 | 5: bookmark the spread 3-4 (its first page).
    h.keys("left left");
    assert_eq!(h.read(|r| r.panes[0].page), 3);
    assert!(!h.read(|r| r.view_bookmarked(0)));
    h.keys("d");
    assert!(h.read(|r| r.view_bookmarked(0)));
    let marks = |h: &mut Harness| h.read(|r| r.lib.bookmarks.get(&path).map(|m| m.iter().copied().collect::<Vec<_>>()));
    assert_eq!(marks(&mut h), Some(vec![3]));
    // Back at the cover, the list goes to it.
    h.keys("home");
    assert_eq!(h.read(|r| r.panes[0].page), 0);
    h.update(|r, cx| r.make_bookmark_thumbs(0, cx));
    assert!(h.wait_for(|r| r.bookmark_thumb(0, 3).map(|_| ())).is_some(), "the page's picture in the list");
    h.update(|r, cx| r.go_to_page(0, 3, cx));
    assert_eq!(h.read(|r| r.panes[0].page), 3);
    // Kept in the database.
    let db = h.read(|r| r.db_path.clone());
    let saved = h.wait_for(|_| {
        let conn = crate::db::open(&db).ok()?;
        crate::db::bookmarks(&conn).ok()?.get(&path).filter(|m| m.contains(&3)).map(|_| ())
    });
    assert_eq!(saved, Some(()));
    // D again on the bookmarked spread takes it away.
    h.keys("d");
    assert_eq!(marks(&mut h), None);
    // The list's × takes a bookmark away too.
    h.keys("d");
    assert_eq!(marks(&mut h), Some(vec![3]));
    h.update(|r, cx| r.remove_bookmark(0, 3, cx));
    assert_eq!(marks(&mut h), None);
}

/// A page that cannot be read leaves the other page of its spread shown.
#[gpui::test]
fn a_broken_page_leaves_the_other_page_of_its_spread(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let files: [(&str, &[u8]); 4] =
        [("01.png", &page), ("02.png", b"not a picture"), ("03.png", &page), ("04.png", &page)];
    crate::book::tests::zip_of(&dir.join("vol.cbz"), &files);
    h.update(|r, cx| r.rescan(cx));
    let b = h.wait_for(|r| r.lib.find(&dir.join("vol.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_frame(0));
    // The cover alone, then pages 2-3: page 2 cannot be read.
    h.keys("left");
    assert_eq!(h.wait_for(|r| (r.panes[0].page == 1 && r.panes[0].full == (60, 90)).then_some(())), Some(()));
    assert!(h.read(|r| r.panes[0].error.is_none()), "page 3 shows");
}

/// A book open while the library changes around it keeps reading the same
/// book: its entry is looked up again.
#[gpui::test]
fn an_open_book_follows_its_file_when_the_library_changes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = png(120, 60, 80);
    let files: [(&str, &[u8]); 3] = [("01.png", &page), ("02.png", &page), ("03.png", &page)];
    std::fs::create_dir_all(&dir).unwrap();
    crate::book::tests::zip_of(&dir.join("zz.cbz"), &files);
    picture(&dir.join("a.jpg"), 40, 40, 1);
    let book = dir.join("zz.cbz").canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let b = h.wait_for(|r| r.lib.find(&book)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    let vertical = crate::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    // Files before it in the library go: every entry after them moves.
    std::fs::remove_file(dir.join("a.jpg")).unwrap();
    std::fs::remove_file(h._dir.0.join("Pictures/broken.jpg")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&dir.join("a.jpg")).is_none().then_some(())).is_some());
    h.settle();
    let (open, current) = h.read(|r| (r.panes[0].book.as_ref().map(|b| b.0), r.panes[0].current()));
    assert_eq!(open, current, "the book open is the pane's item");
    assert_eq!(h.read(|r| open.and_then(|k| r.lib.path(k)).map(Path::to_path_buf)), Some(book));
    assert!(h.read(|r| r.strip_visible(0)).is_some(), "the column still draws");
}

/// Back in the library after files arrived while the viewer was open, the
/// file the viewer showed last is the one selected, though every entry
/// after the new file moved.
#[gpui::test]
fn the_library_selects_what_the_viewer_showed_after_a_rescan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/esc");
    std::fs::create_dir_all(&dir).unwrap();
    picture(&dir.join("b.jpg"), 40, 40, 1);
    picture(&dir.join("c.jpg"), 40, 40, 2);
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let b = h.wait_for(|r| r.lib.find(&dir.join("b.jpg"))).unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_frame(0));
    h.keys("right");
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.panes[0].current());
    assert_eq!(h.name(shown), "c.jpg");
    // A file that sorts first arrives: b and c move up one.
    picture(&dir.join("a.jpg"), 40, 40, 3);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&dir.join("a.jpg"))).is_some());
    h.update(|r, cx| r.go_browse(None, cx));
    assert_eq!(h.selected_name(), "c.jpg");
}

/// In vertical scroll a last page several screens tall is not read through
/// when its top reaches the top of the pane, only once the column is
/// scrolled to its end.
#[gpui::test]
fn a_tall_last_page_is_read_through_only_at_its_end(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let png = |w: u32, ht: u32| png(w, ht, 90);
    let (short, tall) = (png(60, 90), png(60, 1200));
    std::fs::create_dir_all(&dir).unwrap();
    crate::book::tests::zip_of(&dir.join("t.cbz"), &[("01.png", &short), ("02.png", &short), ("03.png", &tall)]);
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("t.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    let vertical = crate::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    // Down a little at a time until the tall page's top is at the top.
    for _ in 0..400 {
        if h.read(|r| r.panes[0].page) == 2 {
            break;
        }
        h.update(|r, cx| r.scroll_strip(0, 20.0, cx));
    }
    assert_eq!(h.read(|r| r.panes[0].page), 2);
    assert!(!h.read(|r| r.strip_at_end(0)), "most of the page is below");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(a)), Some(2), "not read through yet");
    // At the end of the column: read through.
    h.update(|r, cx| r.scroll_strip(0, 1.0e6, cx));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(a)), None, "read through");
}

/// Another book opens at its cover, not at the page the last one was on.
#[gpui::test]
fn another_book_opens_at_its_cover(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.cbz", "b.cbz"] {
        comic(&dir.join(name), (1..=6).map(|k| page(k * 30)));
    }
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    let b = h.wait_for(|r| r.lib.find(&dir.join("b.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    h.keys("left left");
    assert_eq!(h.read(|r| r.panes[0].page), 3);
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(k, _)| *k == b).then_some(())).is_some());
    assert_eq!(h.read(|r| r.panes[0].page), 0);
}

/// A book taken off Continue watching stays off while it is open at the
/// same page, and comes back once a page is turned.
#[gpui::test]
fn a_book_taken_off_continue_watching_stays_off_until_a_page_turns(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("a.cbz"), (1..=6).map(|k| page(k * 30)));
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == a).then_some(())).is_some());
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.continue_entries()), vec![a]);

    h.update(|r, cx| r.drop_from_continue(a, cx));
    h.update(|r, cx| r.tick(cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.toggle_private(cx));
    assert!(h.read(|r| r.lib.continue_entries().is_empty()), "the open page is not noted again");
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.continue_entries()), vec![a], "a turned page brings it back");
}

/// A book opens where reading stopped, saved for the next start; from the
/// cover or read to its end, it opens at the cover. Turning pages in it,
/// Home too, is never taken back to that page.
#[gpui::test]
fn a_book_opens_again_where_reading_stopped(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.cbz", "b.cbz"] {
        comic(&dir.join(name), (1..=6).map(|k| page(k * 30)));
    }
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    let b = h.wait_for(|r| r.lib.find(&dir.join("b.cbz").canonicalize().ok()?)).unwrap();
    let open = |h: &mut Harness, k: usize| {
        h.update(|r, cx| r.play_in_pane(0, k, cx));
        assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == k).then_some(())).is_some());
        h.read(|r| r.panes[0].page)
    };
    assert_eq!(open(&mut h, a), 0, "never read: the cover");
    // The cover, then 2-3, then 4-5 (pages 1 and 3 from 0).
    h.keys("left left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(a)), Some(3));
    assert_eq!(h.read(|r| r.lib.continue_entries()), vec![a], "listed to go on with");
    assert_eq!(open(&mut h, b), 0, "another book: its own cover");
    assert_eq!(open(&mut h, a), 3, "back in the first: where reading stopped");
    // Saved for the next start.
    let db = h.read(|r| r.db_path.clone());
    let id = h.read(|r| r.lib.entries[a].id);
    h.update(|r, _| r.save_watch());
    let saved = h.wait_for(|_| {
        let w = crate::db::watch(&crate::db::open(&db).ok()?).ok()?.get(&id).copied()?;
        (w.position == 3.0 && w.duration == Some(6.0)).then_some(())
    });
    assert!(saved.is_some(), "the page and the page count are in the database");
    // Home in the book stays at the cover, and the book opens there again.
    h.keys("home");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| (r.panes[0].page, r.lib.resume_page(a))), (0, None));
    assert_eq!(open(&mut h, b), 0);
    assert_eq!(open(&mut h, a), 0);
    // Read to the last spread: done, it starts over and leaves the list.
    h.keys("left left");
    h.update(|r, cx| r.tick(cx));
    h.keys("end");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(a)), None);
    assert!(h.read(|r| r.lib.continue_entries().is_empty()));
}

/// A file added in front of an open book moves the book along the library;
/// Home in it still goes to the cover, and the page kept is not put back.
#[gpui::test]
fn home_in_a_book_moved_by_a_rescan_stays_at_the_cover(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("m.cbz"), (1..=6).map(|k| page(k * 30)));
    h.update(|r, cx| r.rescan(cx));
    let path = dir.join("m.cbz").canonicalize().unwrap();
    let b = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == b).then_some(())).is_some());
    h.keys("left left");
    h.update(|r, cx| r.tick(cx));
    picture(&dir.join("a.jpg"), 40, 40, 1);
    h.update(|r, cx| r.rescan(cx));
    let moved = h.wait_for(|r| r.lib.find(&path).filter(|&k| k != b)).unwrap();
    h.settle();
    assert_eq!(h.read(|r| r.panes[0].book.as_ref().map(|(o, _)| *o)), Some(moved));
    h.keys("home");
    h.settle();
    assert_eq!(h.read(|r| r.panes[0].page), 0, "Home goes to the cover");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(moved)), None, "and the cover is what is kept");
}

/// End and at once on past the book, before a tick: it was read through.
#[gpui::test]
fn a_book_left_at_once_from_its_end_counts_as_read(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.cbz", "b.cbz"] {
        comic(&dir.join(name), (1..=6).map(|k| page(k * 30)));
    }
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == a).then_some(())).is_some());
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(a)), Some(1));
    h.keys("end left");
    assert_ne!(h.read(|r| r.panes[0].current()), Some(a), "on to the next book");
    assert_eq!(h.read(|r| r.lib.resume_page(a)), None, "read through");
}

/// Stepping back into a book from the next item lands on its last page,
/// not on the page reading stopped at.
#[gpui::test]
fn stepping_back_into_a_book_lands_on_its_end_even_with_a_page_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.cbz", "b.cbz"] {
        comic(&dir.join(name), (1..=6).map(|k| page(k * 30)));
    }
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    let b = h.wait_for(|r| r.lib.find(&dir.join("b.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == a).then_some(())).is_some());
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(a)), Some(1));
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == b).then_some(())).is_some());
    // Right (back, reading right to left) from b's cover: a's last spread.
    h.keys("right");
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == a).then_some(())).is_some());
    assert_eq!(h.read(|r| r.panes[0].page), 5);
}

/// A change made just before quitting is in the next session: the session
/// was written only on the timer, every second.
#[gpui::test]
fn the_last_change_before_quitting_is_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.set_split(2, cx));
    // No tick: straight to quitting.
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.loaded.then_some(())).is_some());
    assert_eq!(h.read(|r| r.split()), 2);
}

/// A book opened in private mode, and its view changed (B) once private
/// mode is off, is still the one opened in private and stays out of the
/// session.
#[gpui::test]
fn a_book_opened_in_private_keeps_out_of_the_session_when_its_view_changes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let names: Vec<String> = (1..=6).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    crate::book::tests::zip_of(&dir.join("a.cbz"), &files);
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == a).then_some(())).is_some());
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.private));
    h.update(|r, cx| r.toggle_book(0, cx));
    assert!(h.read(|r| r.session().panes[0].is_none()), "the book opened in private is not recorded");
}

/// Private mode (Ctrl+Shift+N) keeps no history: the page a book is read
/// to is not noted and the session is not written; out of it, both are
/// again.
#[gpui::test]
fn private_mode_keeps_no_history(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let names: Vec<String> = (1..=12).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    crate::book::tests::zip_of(&dir.join("a.cbz"), &files);
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    let session = h.read(|r| crate::session::file(&r.db_path));
    h.keys("ctrl-shift-n");
    assert!(h.read(|r| r.private));
    let _ = std::fs::remove_file(&session);
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == a).then_some(())).is_some());
    h.keys("left");
    h.keys("left");
    h.update(|r, cx| {
        r.tick(cx);
        r.save_video_places();
        r.save_session();
    });
    assert_eq!(h.read(|r| r.lib.resume_page(a)), None, "no page noted");
    assert!(!session.exists(), "no session written");
    // Out of it: the page is noted again, and the session written.
    h.keys("ctrl-shift-n");
    h.keys("left");
    h.update(|r, cx| {
        r.tick(cx);
        r.save_session();
    });
    assert!(h.read(|r| r.lib.resume_page(a)).is_some());
    assert!(session.exists());
}

/// A folder looked at in private mode is not where the next start opens:
/// the session keeps the list that was open when the mode came on, until
/// the list is changed with the mode off.
#[gpui::test]
fn a_folder_seen_in_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("trip")), cx));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.private));
    assert_eq!(h.read(|r| r.session().scope), Scope::All, "the list from before");
    // In and out again without changing list: still not the folder.
    h.keys("ctrl-shift-n");
    h.keys("ctrl-shift-n");
    assert_eq!(h.read(|r| r.session().scope), Scope::All);
    // Chosen in public, it is kept.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("trip")), cx));
    assert_eq!(h.read(|r| r.session().scope), Scope::Folder(src.join("trip")));
}

/// What a pane opened in private mode stays out of the record after the
/// mode ends: back in the library, turning it off writes no session with
/// that book, and turning it on again notes no page of it.
#[gpui::test]
fn a_pane_opened_in_private_mode_stays_private(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let names: Vec<String> = (1..=12).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    crate::book::tests::zip_of(&dir.join("secret.cbz"), &files);
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&dir.join("secret.cbz").canonicalize().ok()?)).unwrap();
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == a).then_some(())).is_some());
    h.keys("left");
    h.keys("left");
    h.keys("escape");
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.tick(cx);
        r.save_session();
    });
    let session = h.read(|r| crate::session::file(&r.db_path));
    let text = std::fs::read_to_string(&session).unwrap_or_default();
    assert!(!text.contains("secret.cbz"), "{text}");
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(a)), None);
}

/// The info panel shows the prompt an AI image generator wrote into a PNG.
#[gpui::test]
fn the_info_panel_reads_a_generated_pictures_prompt(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/ai");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("duck.png");
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        let mut enc = png::Encoder::new(file, 8, 8);
        enc.set_color(png::ColorType::Rgb);
        enc.add_text_chunk(
            "parameters".into(),
            "photo of a duck\nNegative prompt: monochrome\nSteps: 15, Sampler: UniPC, Seed: 235284042".into(),
        )
        .unwrap();
        enc.write_header().unwrap().write_image_data(&[90; 8 * 8 * 3]).unwrap();
    }
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.keys("i");
    let g = h
        .wait_for(|r| r.panes[0].info.as_ref().filter(|(at, _)| *at == i).and_then(|(_, info)| info.generation.clone()))
        .unwrap();
    assert_eq!((g.tool, g.prompt.as_str()), ("AUTOMATIC1111", "photo of a duck"));
    assert_eq!(g.negative.as_deref(), Some("monochrome"));
    assert_eq!(g.settings.as_deref(), Some("Steps: 15, Sampler: UniPC, Seed: 235284042"));
}

/// A rescan that moves the files leaves each prompt with its own picture:
/// the panel kept its details by place in the library, and the picture
/// that came to that place showed (and copied) another one's prompt.
#[gpui::test]
fn prompts_stay_with_their_pictures_across_a_rescan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/ai");
    std::fs::create_dir_all(&dir).unwrap();
    let png = |name: &str, prompt: &str| {
        let file = std::io::BufWriter::new(std::fs::File::create(dir.join(name)).unwrap());
        let mut enc = png::Encoder::new(file, 8, 8);
        enc.set_color(png::ColorType::Rgb);
        enc.add_text_chunk("parameters".into(), format!("{prompt}\nSteps: 15, Seed: 1")).unwrap();
        enc.write_header().unwrap().write_image_data(&[90; 8 * 8 * 3]).unwrap();
    };
    png("b.png", "a bird");
    png("c.png", "a cat");
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let c = h.wait_for(|r| r.lib.find(&dir.join("c.png"))).unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    h.update(|r, cx| r.play_in_pane(0, c, cx));
    assert!(h.wait_frame(0));
    h.keys("i");
    let prompt = |h: &mut Harness| {
        h.wait_for(|r| {
            let i = r.panes[0].current()?;
            let (at, info) = r.panes[0].info.as_ref().filter(|(at, _)| *at == i)?;
            Some((r.lib.path(*at)?.file_name()?.to_string_lossy().into_owned(), info.generation.clone()?.prompt))
        })
    };
    assert_eq!(prompt(&mut h), Some(("c.png".into(), "a cat".into())));
    // A picture that sorts first arrives; b takes the place c had.
    png("a.png", "an ant");
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&dir.join("a.png"))).is_some());
    assert_eq!(prompt(&mut h), Some(("c.png".into(), "a cat".into())), "still c's");
    h.keys("left");
    assert!(h.wait_frame(0));
    assert_eq!(prompt(&mut h), Some(("b.png".into(), "a bird".into())));
}

/// Ctrl+R turns the picture on screen a quarter clockwise and keeps it in
/// the library database, the file untouched; Ctrl+Shift+R turns it back.
#[gpui::test]
fn ctrl_r_turns_a_picture_and_keeps_the_turn(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/turn");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("wide.png");
    image::RgbImage::from_pixel(80, 40, image::Rgb([200, 30, 30])).save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let full = |h: &mut Harness, want: (u32, u32)| h.wait_for(|r| (r.panes[0].full == want).then_some(())).is_some();
    assert!(full(&mut h, (80, 40)));
    h.keys("ctrl-r");
    assert!(full(&mut h, (40, 80)), "turned a quarter");
    let db = h.read(|r| r.db_path.clone());
    let kept = || crate::db::turns(&crate::db::open(&db).unwrap()).unwrap().get(&path).copied();
    // Written by the one writer of marks, a moment later.
    let kept_is = |h: &mut Harness, want: Option<u8>| h.wait_for(|_| (kept() == want).then_some(())).is_some();
    assert!(kept_is(&mut h, Some(1)));
    h.keys("ctrl-r");
    assert!(full(&mut h, (80, 40)), "upside down");
    assert!(kept_is(&mut h, Some(2)));
    h.keys("ctrl-shift-r");
    h.keys("ctrl-shift-r");
    assert!(full(&mut h, (80, 40)));
    assert!(kept_is(&mut h, None), "back as the file has it");
    // Pressed twice before the first turn shows: both count, upside down.
    h.update(|r, cx| {
        r.turn_picture(0, 1, cx);
        r.turn_picture(0, 1, cx);
    });
    assert!(kept_is(&mut h, Some(2)), "the second press is not lost");
    assert!(full(&mut h, (80, 40)));
    h.update(|r, cx| {
        r.turn_picture(0, 3, cx);
        r.turn_picture(0, 3, cx);
    });
    assert!(kept_is(&mut h, None));
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is never written");
    // Plain R still changes the play order.
    let order = h.read(|r| r.panes[0].mode(false));
    h.keys("r");
    assert_ne!(h.read(|r| r.panes[0].mode(false)), order);
}

/// Volume 2 listed before volume 1 (larger, sorted by size): going on from
/// 1 to 2 is not a step round the list, so no "back to the first" note, and
/// a slideshow playing in order does not stop there.
#[gpui::test]
fn the_next_volume_earlier_in_the_list_is_not_a_wrap(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(60, 90, v);
    let book = |name: &str, n: u8| {
        comic(&dir.join(name), (1..=n).map(|k| page(k * 20)));
    };
    book("vol1.cbz", 2);
    book("vol2.cbz", 5);
    h.update(|r, cx| {
        r.sort = SortBy::Size;
        r.rescan(cx);
    });
    let find = |h: &mut Harness, n: &str| {
        let p = dir.join(n);
        h.wait_for(move |r| r.lib.find(&p.canonicalize().ok()?)).unwrap()
    };
    let (v1, v2) = (find(&mut h, "vol1.cbz"), find(&mut h, "vol2.cbz"));
    let folder = dir.canonicalize().unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(folder.clone()), cx));
    let shown = h.wait_for(|r| (r.shown.len() == 2).then(|| r.shown.clone())).unwrap();
    assert_eq!(shown, vec![v2, v1], "vol2 first");
    h.update(|r, cx| r.play_in_pane(0, v1, cx));
    let on = |h: &mut Harness, i: usize| {
        h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == i).then_some(())).is_some()
    };
    assert!(on(&mut h, v1));
    h.keys("end");
    h.keys("left");
    assert!(on(&mut h, v2));
    let note = h.read(|r| r.note_over(0)).unwrap_or_default();
    assert!(!note.contains("first"), "{note}");
    // A slideshow in order goes on from vol1's end to vol2 too.
    h.update(|r, cx| r.play_in_pane(0, v1, cx));
    assert!(on(&mut h, v1));
    h.keys("end");
    h.update(|r, cx| {
        let p = &mut r.panes[0];
        p.stop_at_end = true;
        p.auto_step_next = true;
        r.advance(0, 1, cx);
    });
    assert!(on(&mut h, v2), "the slideshow stopped at vol1's end");
}

/// "Split wide pages" shows a wide page as its two halves, the right one
/// first in a book read right to left; a bookmark and the page reading
/// stopped at keep to the book's own pages either way.
#[gpui::test]
fn split_wide_pages_shows_halves_and_keeps_bookmarks(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let png = |w: u32, h: u32| png(w, h, 90);
    let (tall, wide) = (png(60, 90), png(120, 90));
    let path = dir.join("w.cbz");
    crate::book::tests::zip_of(&path, &[("1.png", &tall), ("2.png", &wide), ("3.png", &tall), ("4.png", &tall)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let pages = |h: &mut Harness| h.read(|r| r.panes[0].book.as_ref().map(|(_, p)| p.len()));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    let single = crate::book::Layout { spread: false, rtl: true, vertical: false, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(single), cx));
    assert_eq!(pages(&mut h), Some(4));
    h.update(|r, cx| r.toggle_split_wide(cx));
    assert_eq!(pages(&mut h), Some(5), "the wide page in two");
    let names = h.read(|r| r.panes[0].book.as_ref().unwrap().1.as_ref().clone());
    assert_eq!(&names[1..3], ["#right/2.png", "#left/2.png"]);
    // The left half (third shown page) bookmarked: the book's page 2.
    h.update(|r, cx| r.go_to_page(0, 2, cx));
    h.update(|r, cx| r.toggle_bookmark(0, cx));
    assert_eq!(h.read(|r| r.book_bookmarks(0).cloned()), Some([1].into_iter().collect()));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(i)), Some(1), "the book's own page");
    // Whole again: still on page 2, still bookmarked.
    h.update(|r, cx| r.toggle_split_wide(cx));
    assert_eq!((pages(&mut h), h.read(|r| r.panes[0].page)), (Some(4), 1));
    assert!(h.read(|r| r.view_bookmarked(0)));
    assert!(!h.read(|r| r.session().split_wide));
}

/// A wide last page split in two: on its first half the book is not read
/// through yet, so it opens there again; on its second half it is.
#[gpui::test]
fn the_first_half_of_a_wide_last_page_keeps_the_place(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let png = |w: u32, h: u32| png(w, h, 90);
    let (tall, wide) = (png(60, 90), png(120, 90));
    let path = dir.join("end.cbz");
    crate::book::tests::zip_of(&path, &[("1.png", &tall), ("2.png", &tall), ("3.png", &wide)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    let single = crate::book::Layout { spread: false, rtl: false, vertical: false, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(single), cx));
    h.update(|r, cx| r.toggle_split_wide(cx));
    assert_eq!(h.read(|r| r.panes[0].book.as_ref().map(|(_, p)| p.len())), Some(4));
    h.update(|r, cx| r.go_to_page(0, 2, cx));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(i)), Some(2), "the last page, half read");
    h.update(|r, cx| r.go_to_page(0, 3, cx));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.lib.resume_page(i)), None, "read through");
}

/// "Crop margins" shows a book's pages without their plain border, and
/// with it again when switched off.
#[gpui::test]
fn crop_margins_shows_pages_without_their_border(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // 200 x 300, white around a dark block from (20, 30) to (180, 270).
    let mut img = image::RgbImage::from_pixel(200, 300, image::Rgb([250, 250, 250]));
    for y in 30..270 {
        for x in 20..180 {
            img.put_pixel(x, y, image::Rgb([30, 30, 60]));
        }
    }
    let mut page = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut page), image::ImageFormat::Png).unwrap();
    let path = dir.join("one.cbz");
    crate::book::tests::zip_of(&path, &[("1.png", &page)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let full = |h: &mut Harness, want: (u32, u32)| h.wait_for(|r| (r.panes[0].full == want).then_some(())).is_some();
    assert!(full(&mut h, (200, 300)), "the whole page");
    h.update(|r, cx| r.toggle_crop(cx));
    assert!(full(&mut h, (160, 240)), "the page without its border");
    assert!(h.read(|r| r.session().crop_margins), "kept with the session");
    h.update(|r, cx| r.toggle_crop(cx));
    assert!(full(&mut h, (200, 300)), "whole again");
    // Zoomed far in and locked there, switching again: the pages are put
    // up anew with the zoom kept, which once asked for the full-size
    // picture of no file and panicked.
    h.update(|r, cx| r.zoom_pane(0, 8.0, (0.0, 0.0), cx));
    h.keys("z");
    assert!(h.read(|r| r.panes[0].lock_view));
    h.update(|r, cx| r.toggle_crop(cx));
    assert!(full(&mut h, (160, 240)), "cropped, zoomed in");
    assert!(h.read(|r| r.panes[0].zoom) > 7.0);
}

/// Past the last page of a book, the next volume of its folder by name,
/// whatever order the list is in; past the first page, the one before.
#[gpui::test]
fn the_end_of_a_book_goes_on_to_the_next_volume(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(60, 90, v);
    let book = |name: &str, n: u8| {
        comic(&dir.join(name), (1..=n).map(|k| page(k * 20)));
    };
    // Largest first, the list puts another book between vol1 and vol2.
    book("vol1.cbz", 6);
    book("other.cbz", 3);
    book("vol2.cbz", 1);
    h.update(|r, cx| {
        r.sort = SortBy::Size;
        r.rescan(cx);
    });
    let find = |h: &mut Harness, n: &str| {
        let p = dir.join(n);
        h.wait_for(move |r| r.lib.find(&p.canonicalize().ok()?)).unwrap()
    };
    let (v1, v2) = (find(&mut h, "vol1.cbz"), find(&mut h, "vol2.cbz"));
    let folder = dir.canonicalize().unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(folder.clone()), cx));
    let shown = h.wait_for(|r| (r.shown.len() == 3).then(|| r.shown.clone())).unwrap();
    let after_v1 = shown[(shown.iter().position(|&k| k == v1).unwrap() + 1) % 3];
    assert_ne!(after_v1, v2, "the list itself would not go to vol2");
    h.update(|r, cx| r.play_in_pane(0, v1, cx));
    let on = |h: &mut Harness, i: usize| {
        h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|(o, _)| *o == i).then_some(())).is_some()
    };
    assert!(on(&mut h, v1));
    // Read right to left: End is the last spread, Left goes past it.
    h.keys("end");
    h.keys("left");
    assert!(on(&mut h, v2), "vol2, not the next tile");
    assert_eq!(h.read(|r| r.panes[0].page), 0);
    // Back (Right) from vol2's cover: vol1's last spread.
    h.keys("right");
    assert!(on(&mut h, v1));
    assert_eq!(h.read(|r| r.panes[0].page), 5);
    // Its end was only stepped back onto: vol1 was read to it above, but
    // with that mark off it does not come back until a page before is seen.
    assert!(h.read(|r| r.lib.is_finished(v1)));
    h.update(|r, _| r.lib.unfinish(v1));
    h.update(|r, cx| r.tick(cx));
    assert!(!h.read(|r| r.lib.is_finished(v1)), "stepped back onto its end");
    h.keys("right");
    h.update(|r, cx| r.tick(cx));
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.lib.is_finished(v1)), "read on to its end");
}

#[gpui::test]
fn a_tall_page_in_vertical_scroll_is_decoded_again_at_its_real_shape(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // Five times as tall as wide: far past the guessed shape (1.42).
    let mut page = Vec::new();
    image::RgbImage::from_pixel(600, 3000, image::Rgb([90, 90, 90]))
        .write_to(&mut std::io::Cursor::new(&mut page), image::ImageFormat::Jpeg)
        .unwrap();
    let path = dir.join("tall.cbz");
    crate::book::tests::zip_of(&path, &[("1.jpg", &page)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = crate::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    let need = |r: &Rosier| {
        let (_, shown) = r.strip_visible(0)?;
        let p = &r.panes[0];
        let px = shown[0].2 * p.px_size.0 as f32 / p.rect.2.max(1.0);
        Some(((px * 5.0).ceil() as u32).min(3000))
    };
    let long = |r: &Rosier| {
        r.panes[0].strip.first().map(|s| {
            let size = s.image.size(0);
            i32::from(size.width).max(i32::from(size.height)) as u32
        })
    };
    assert!(
        h.wait_for(|r| (r.panes[0].aspects.contains_key(&path.join("1.jpg"))
            && long(r).zip(need(r)).is_some_and(|(l, n)| l + 2 >= n))
        .then_some(()))
            .is_some(),
        "decoded at {:?}, the column needs {:?}",
        h.read(long),
        h.read(need)
    );
}

/// Page Up/Down, Home and End in the viewer step through the pictures as
/// they do through the grid's tiles.
#[gpui::test]
fn page_keys_step_through_pictures_in_the_viewer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.shown[1]);
    h.update(|r, cx| r.play_in_pane(0, first, cx));
    assert!(h.wait_frame(0));
    let (pos, n) = h.read(|r| (r.panes[0].pos, r.panes[0].items.len()));
    assert!(n > 3, "{n} items");
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.panes[0].pos), pos + 1);
    h.keys("pageup");
    assert_eq!(h.read(|r| r.panes[0].pos), pos);
    h.keys("end");
    assert_eq!(h.read(|r| r.panes[0].pos), n - 1);
    h.keys("home");
    assert_eq!(h.read(|r| r.panes[0].pos), 0);
    assert_eq!(h.read(|r| r.screen), Screen::Split, "still in the viewer");
    // A step says nothing over the picture, as the title bar has the name
    // and the place; past the last, that it went round to the first.
    let note = |r: &Rosier| r.note_over(0).unwrap_or_default();
    h.keys("right");
    let name = h.read(|r| r.lib.path(r.panes[0].current().unwrap()).unwrap().file_name().unwrap().to_owned());
    assert_eq!(h.read(note), "");
    assert_eq!(h.read(|r| r.title()), Some((name.to_string_lossy().into_owned(), Some(format!("2 / {n}")))));
    h.keys("end right");
    assert_eq!(h.read(note), "Back to the first");
    h.keys("left");
    assert_eq!(h.read(note), "To the last");
    // Gone on to another page of the same book, it is not there any more.
    h.update(|r, _| r.panes[0].page += 1);
    assert_eq!(h.read(note), "");
    h.update(|r, _| r.panes[0].page = 0);
    // Moved on another way meanwhile (the filmstrip): it did not go round.
    h.keys("home right");
    h.keys("end right");
    h.update(|r, cx| {
        r.panes[0].jump(2);
        r.load_current(0, cx);
    });
    assert!(!h.read(note).starts_with("Back"), "{}", h.read(note));
    // ...and coming back to the first does not bring it back.
    h.update(|r, cx| {
        r.panes[0].jump(0);
        r.load_current(0, cx);
    });
    assert!(!h.read(note).starts_with("Back"), "{}", h.read(note));
    // A slideshow's own steps say nothing.
    h.update(|r, cx| {
        r.panes[0].note = None;
        r.panes[0].auto_step_next = true;
        r.advance(0, 1, cx);
    });
    assert_eq!(h.read(note), "");
}

/// Ctrl + plus and minus (and Ctrl + wheel) make a column of pages wider or
/// narrower, no wider than the pane, for as long as the book is open; the
/// page in the middle stays there.
#[gpui::test]
fn ctrl_plus_makes_a_column_of_pages_wider(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(60, 90, v);
    for name in ["a.cbz", "b.cbz"] {
        comic(&dir.join(name), (1..=12).map(|k| page(k * 20)));
    }
    let path = dir.join("a.cbz").canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = crate::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    assert!(h.wait_for(|r| (r.panes[0].strip.len() >= 2).then_some(())).is_some());
    let width = |r: &Rosier| r.strip_visible(0).unwrap().0;
    let usual = h.read(width);
    let pane_w = h.read(|r| r.panes[0].rect.2);
    assert!(usual < pane_w * 0.9, "room to grow: {usual} in {pane_w}");
    // Down into the book, then wider: the page in the middle stays there.
    h.update(|r, cx| r.scroll_strip(0, usual * 4.0, cx));
    let middle = |r: &Rosier| {
        let half = r.panes[0].rect.3 / 2.0;
        let (_, pages) = r.strip_visible(0).unwrap();
        let k = pages.iter().position(|p| p.1 <= half && p.1 + p.3 >= half).unwrap();
        (r.panes[0].page + k, (half - pages[k].1) / pages[k].3)
    };
    let (mid, frac) = h.read(middle);
    h.keys("ctrl-=");
    let wider = h.read(width);
    assert!((wider / usual - 1.15).abs() < 0.01, "{usual} -> {wider}");
    let (mid2, frac2) = h.read(middle);
    assert_eq!(mid2, mid);
    assert!((frac2 - frac).abs() < 0.02, "{frac} -> {frac2}");
    h.keys("ctrl-- ctrl--");
    assert!(h.read(width) < usual);
    // No wider than the pane.
    for _ in 0..30 {
        h.keys("ctrl-=");
    }
    assert!((h.read(width) - pane_w).abs() < 0.5, "{} in {pane_w}", h.read(width));
    // Plain minus still changes the slideshow's interval, not the column.
    let interval = h.read(|r| r.panes[0].interval);
    h.keys("-");
    assert!((h.read(width) - pane_w).abs() < 0.5);
    assert_ne!(h.read(|r| r.panes[0].interval), interval);
    // Another book starts at the usual width.
    let j = h.wait_for(|r| r.lib.find(&dir.join("b.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, j, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    assert!((h.read(width) - usual).abs() < 0.5);
}

#[gpui::test]
fn vertical_scroll_reads_a_book_as_one_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // Eight short wide pages: a few on screen at once, not all.
    let page = |v: u8| png(120, 60, v);
    let path = dir.join("long.cbz");
    comic(&path, (1..=8).map(|k| page(k * 30)));
    picture(&dir.join("zz_after.jpg"), 40, 40, 3);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = crate::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    assert_eq!(h.read(|r| r.strip_at(0)), Some((0, 8)));
    // The pages on screen and the ones after them are decoded, and the
    // column learns each page's real height.
    assert!(h.wait_for(|r| (r.panes[0].strip.len() >= 2).then_some(())).is_some());
    let (cw, shown) = h.read(|r| r.strip_visible(0)).unwrap();
    assert!(cw > 0.0);
    assert!(shown.len() >= 2, "{} pages on screen", shown.len());
    assert!(shown[0].4.is_some(), "the top page is drawn");
    // What the pane draws, which picture in picture draws too, is the column.
    let (layers, column) = h.read(|r| {
        let (_, _, w, h) = r.panes[0].rect;
        let (layers, column) = r.pane_layers(0, w, h);
        (layers.len(), column)
    });
    assert!(column && layers == shown.len(), "{layers} layers for {} pages", shown.len());
    assert!(h.read(|r| r.panes[0].aspects.values().all(|a| (*a - 0.5).abs() < 0.01)));
    // Scrolling moves the top page down the book; above the first page it
    // stops.
    assert!(h.update(|r, cx| r.scroll_strip(0, -10.0, cx)));
    assert!(!h.update(|r, cx| r.scroll_strip(0, (cw * 0.5 + crate::strip::GAP) * 2.5, cx)));
    assert_eq!(h.read(|r| r.panes[0].page), 2);
    assert!(h.wait_for(|r| (r.panes[0].strip.iter().any(|s| s.path.ends_with("03.png"))).then_some(())).is_some());
    // Pages far behind the top one are let go.
    assert!(!h.read(|r| r.panes[0].strip.iter().any(|s| s.path.ends_with("01.png"))));
    // Down moves the column a little, End to its end and Home back to the
    // top, all in the same book.
    let at = |r: &Rosier| (r.panes[0].current(), r.panes[0].page, r.panes[0].scroll);
    let before = h.read(at);
    h.keys("down");
    let after = h.read(at);
    assert_eq!(after.0, Some(i));
    assert!((after.1, after.2) > (before.1, before.2), "{before:?} -> {after:?}");
    h.keys("up");
    assert_eq!(h.read(at), before);
    h.keys("end");
    let end = h.read(at);
    assert_eq!(end.0, Some(i));
    assert!(end.1 >= 5, "{end:?}");
    h.keys("home");
    assert_eq!(h.read(at), (Some(i), 0, 0.0));
    // Page Down is Right: a screen down.
    h.keys("pagedown");
    let paged = h.read(at);
    h.keys("home right");
    assert_eq!(h.read(at), paged);
    // At the end it stops; one more step goes to the next item.
    assert!(h.update(|r, cx| r.scroll_strip(0, 1.0e6, cx)));
    let last = h.read(|r| r.panes[0].page);
    assert!(last >= 5, "{last}");
    // A step that reaches the end stops there; only the next moves on.
    let ph = h.read(|r| r.panes[0].rect.3);
    h.update(|r, cx| r.scroll_strip(0, -0.3 * ph, cx));
    h.keys("right");
    assert_eq!(h.read(|r| (r.panes[0].current(), r.panes[0].page)), (Some(i), last), "the last screen shows");
    h.keys("right");
    assert!(h.wait_frame(0));
    assert_ne!(h.read(|r| r.panes[0].current()), Some(i), "past the end: the next item");
    h.keys("left");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].current()), Some(i));
    // Back to one page at a time lets go of the column.
    h.keys("b");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| (r.strip_at(0), r.panes[0].strip.len())), (None, 0));
    assert_eq!(
        h.read(|r| r.lib.layouts.get(&path).copied()),
        Some(crate::book::Layout { spread: true, rtl: true, vertical: false, cover: true })
    );
    // Two pages a row in the column too, but these pages are wide (spreads
    // scanned as one): each stands alone in its row, as wide as two pages,
    // in the middle.
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let spreads = crate::book::Layout { spread: true, rtl: true, vertical: true, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(spreads), cx));
    assert!(h.wait_for(|r| (r.panes[0].strip.len() >= 3).then_some(())).is_some());
    let (cw, shown) = h.read(|r| r.strip_visible(0)).unwrap();
    let w = h.read(|r| r.panes[0].rect.2);
    assert!(shown.len() >= 2);
    let (cover_x, cover_y, cover_w, cover_h, _) = shown[0];
    let (x, y, pw, _, _) = shown[1];
    assert!((cover_x + cover_w / 2.0 - w / 2.0).abs() < 1.0, "the cover alone, in the middle");
    assert!((pw - cw).abs() < 0.01 && (x + pw / 2.0 - w / 2.0).abs() < 1.0, "a wide page as wide as the column");
    assert!(y >= cover_y + cover_h, "under the cover, not beside it");
}

fn frame_changed(r: &Rosier, before: Option<(i32, i32)>) -> bool {
    r.panes[0].frame.as_ref().map(|f| (i32::from(f.size(0).width), i32::from(f.size(0).height))) != before
}

/// The mouse's side buttons go to the previous and next file.
#[gpui::test]
fn the_side_buttons_go_back_and_forward(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let first = h.read(|r| r.panes[0].current());
    let side = |h: &mut Harness, dir: gpui::NavigationDirection| {
        let at = point(px(400.0), px(300.0));
        let button = gpui::MouseButton::Navigate(dir);
        h.cx.simulate_event(gpui::MouseDownEvent {
            button,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        h.cx.simulate_event(gpui::MouseUpEvent { button, position: at, modifiers: Modifiers::none(), click_count: 1 });
        h.settle();
    };
    side(&mut h, gpui::NavigationDirection::Forward);
    let next = h.read(|r| r.panes[0].current());
    assert_ne!(next, first, "forward: the next file");
    side(&mut h, gpui::NavigationDirection::Back);
    assert_eq!(h.read(|r| r.panes[0].current()), first, "back: the one before");
}

#[gpui::test]
fn book_view_shows_a_folder_two_pictures_at_a_time(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].layout), None, "folders start one item at a time");
    h.keys("b");
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.reads_rtl(0)), "laid out right to left");
    let turn = h.read(|r| {
        r.help_groups().into_iter().flat_map(|(_, rows)| rows).find(|(k, _)| *k == ["←", "→"]).map(|(_, l)| l)
    });
    assert_eq!(turn, Some("help.rtlturn"), "the shortcut sheet says so");
    let start = h.read(|r| r.panes[0].pos);
    h.keys("left");
    let next = h.read(|r| r.panes[0].pos);
    assert!(next == start + 2 || start == 0 && next == 1, "{start} -> {next}");
    h.keys("b");
    assert_eq!(h.read(|r| r.panes[0].layout), None);
}

#[gpui::test]
fn a_motion_photo_plays_its_motion_once_over_the_still(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/phone");
    std::fs::create_dir_all(&dir).unwrap();
    let mp4 = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4")).unwrap();
    let path = dir.join("PXL_20240101_120000.MP.jpg");
    std::fs::write(&path, crate::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    let path = path.canonicalize().unwrap();
    image::RgbImage::new(8, 8).save(dir.join("PXL_20240101_120001.jpg")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.wait_for(|r| {
        (r.lib.items_for(&crate::pane::PaneSource::Folder(dir.canonicalize().unwrap())).len() == 2).then_some(())
    });
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| r.panes[0].has_motion.then_some(())).is_some(), "found as a motion photo");
    assert!(h.wait_for(|r| r.panes[0].motion_frame.as_ref().map(|_| ())).is_some(), "its motion plays");
    // Once played, the still is back.
    assert!(h.wait_for(|r| (r.panes[0].motion.is_none() && r.panes[0].motion_frame.is_none()).then_some(())).is_some());
    assert!(h.read(|r| r.panes[0].frame.is_some()));
    // A plain photo has none.
    h.keys("right");
    assert!(h.wait_for(|r| (r.panes[0].shown.is_some() && r.panes[0].shown != Some(i)).then_some(())).is_some());
    assert!(!h.read(|r| r.panes[0].has_motion));
}

#[gpui::test]
fn pointer_over_a_pane_shows_its_controls(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.cx.simulate_mouse_move(point(px(200.0), px(200.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.controls_visible(0)));
    // Clicking the media area focuses the pane and keeps it playing.
    h.cx.simulate_click(point(px(200.0), px(200.0)), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.focused), 0);
}

/// A key pressed with the pointer resting over the picture leaves the
/// controls up: the pointer is still over the pane.
#[gpui::test]
fn a_key_leaves_the_controls_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.panes[0].rect);
    h.cx.simulate_mouse_move(point(px(x0 + w / 4.0), px(y0 + ph / 2.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.controls_visible(0)));
    h.keys("i");
    assert_eq!(h.read(|r| r.hover_pane), Some(0));
    assert!(h.read(|r| r.controls_visible(0)));
}

/// The volume over the speaker keeps the controls up while it is open, and
/// the pointer moving on over the pane closes it.
#[gpui::test]
fn the_volume_closes_when_the_pointer_moves_on(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.vol_open = Some(0);
        r.pointer_moved_at = Instant::now() - Duration::from_secs(60);
        cx.notify();
    });
    assert!(h.read(|r| r.controls_visible(0)), "the controls stay up under the open volume");
    h.cx.simulate_mouse_move(point(px(200.0), px(200.0)), None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.vol_open), None);
}

/// A pinch on a touchpad comes as many small steps. Over a picture they add
/// up to a zoom around the pointer, from fit too, and over the library to
/// larger tiles. In vertical scroll the column grows.
#[gpui::test]
fn a_pinch_zooms_the_picture_the_column_and_the_tiles(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pinch = |h: &mut Harness, at: gpui::Point<gpui::Pixels>, delta: f32| {
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        for _ in 0..30 {
            h.cx.simulate_event(gpui::PinchEvent { position: at, delta, ..Default::default() });
        }
        h.settle();
    };
    let tile = h.read(|r| r.tile_size);
    pinch(&mut h, point(px(600.0), px(300.0)), 0.01);
    let larger = h.read(|r| r.tile_size);
    assert!(larger > tile * 1.2, "{tile} to {larger}");
    // Over the sidebar nothing changes, as with the wheel.
    pinch(&mut h, point(px(80.0), px(300.0)), 0.01);
    assert_eq!(h.read(|r| r.tile_size), larger);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x, y, w, ht) = h.read(|r| r.panes[0].rect);
    let top = h.read(|r| r.titlebar_h);
    let at = point(px(x + w * 0.75), px(top + y + ht / 2.0));
    let (item, page) = h.read(|r| (r.panes[0].current(), r.panes[0].page));
    pinch(&mut h, at, 0.01);
    let zoom = h.read(|r| r.panes[0].zoom);
    assert!((zoom - 1.01f32.powi(30)).abs() < 0.01, "{zoom}");
    assert!(h.read(|r| r.panes[0].pan.0) < 0.0, "the point under the pointer stays");
    assert_eq!(h.read(|r| (r.panes[0].current(), r.panes[0].page)), (item, page), "no step to another picture");
    // Back through fit, which holds it, and on to smaller.
    pinch(&mut h, at, -0.01);
    let zoom = h.read(|r| r.panes[0].zoom);
    assert!((0.95..=1.0).contains(&zoom), "{zoom}");
    let vertical = crate::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    h.settle();
    let narrow = h.read(|r| r.strip_scale(0));
    pinch(&mut h, at, -0.01);
    assert!(h.read(|r| r.strip_scale(0)) < narrow);
}

/// Opens `name` of the library in the focused pane, through its folder.
fn open_named(h: &mut Harness, name: &str) {
    let i = h.wait_for(|r| r.lib.entries.iter().position(|e| e.path.ends_with(name))).unwrap();
    let dir = h.read(|r| r.lib.entries[i].path.parent().unwrap().to_path_buf());
    h.update(|r, cx| r.set_scope(Scope::Folder(dir), cx));
    h.update(|r, cx| r.open(i, cx));
    let f = h.read(|r| r.focused);
    assert!(h.wait_frame(f), "{name}");
}

const COLUMN: crate::book::Layout = crate::book::Layout { spread: false, rtl: false, vertical: true, cover: false };

/// `2` gives the focus to the new, empty pane. Space there started its
/// slideshow unseen, and the picture chosen next went on by itself. Mute
/// and the speed were set unseen too.
#[gpui::test]
fn keys_that_play_do_nothing_in_an_empty_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_0.jpg");
    h.keys("2");
    assert_eq!(h.read(|r| r.focused), 1);
    let set = |r: &Rosier| {
        let p = &r.panes[1];
        (p.slideshow, p.paused, p.muted, p.speed, p.interval, p.shuffle, p.repeat_one, p.stop_at_end, p.lock_view)
    };
    let before = h.read(set);
    h.keys("space s m > r z = .");
    assert_eq!(h.read(set), before);
}

/// A step in a list of one picture has nowhere to go. It loaded the
/// picture again, which lost its zoom, and a video its tracks and A-B loop.
#[gpui::test]
fn a_step_in_a_list_of_one_leaves_it_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "late.jpg");
    h.update(|r, _| r.panes[0].zoom = 2.0);
    let generation = h.read(|r| r.panes[0].generation);
    for keys in ["right", "left", "pagedown", "pageup"] {
        h.keys(keys);
        assert_eq!(h.read(|r| (r.panes[0].zoom, r.panes[0].generation)), (2.0, generation), "{keys}");
    }
    // One that failed to open is tried again.
    h.update(|r, _| r.panes[0].error = Some(crate::viewer::cannot_open(Path::new("late.jpg"))));
    h.keys("right");
    assert_ne!(h.read(|r| r.panes[0].generation), generation);
}

/// The time spent in the library is not the picture's: back in the viewer
/// a slideshow moved on at once.
#[gpui::test]
fn a_slideshow_counts_from_the_return_to_the_viewer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_0.jpg");
    let was = h.read(|r| r.panes[0].current());
    h.keys("space escape");
    h.update(|r, _| r.panes[0].shown_at = Instant::now() - Duration::from_secs(60));
    h.keys("escape");
    assert!(h.read(|r| r.screen == Screen::Split && r.panes[0].slideshow));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.panes[0].current()), was);
    h.update(|r, _| r.panes[0].shown_at = Instant::now() - Duration::from_secs(60));
    h.update(|r, cx| r.tick(cx));
    assert_ne!(h.read(|r| r.panes[0].current()), was, "it still runs");
}

/// The folder the grid shows was renamed outside: the grid said "Nothing
/// here matches", and so it did after a restart. The nearest folder still
/// there shows instead.
#[gpui::test]
fn the_grid_leaves_a_folder_that_is_gone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h._dir.0.join("Pictures").canonicalize().unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("trip/day2")), cx));
    std::fs::rename(src.join("trip/day2"), src.join("trip/day3")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&src.join("trip/day3/late.jpg"))).is_some());
    assert_eq!(h.read(|r| r.scope.clone()), Scope::Folder(src.join("trip")));
    assert_eq!(h.read(|r| r.shown.len()), 7);
    // The next one up has files only in its folders: shown with "own files
    // only", as the folder left was, it would be empty.
    h.update(|r, _| r.subfolders = Subfolders::Excluded);
    std::fs::remove_dir_all(src.join("trip")).unwrap();
    std::fs::remove_file(src.join("broken.jpg")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&src.join("trip/day3/late.jpg")).is_none().then_some(())).is_some());
    assert_eq!(h.read(|r| r.scope.clone()), Scope::Folder(src));
    assert_eq!(h.read(|r| r.shown.len()), 3);
}

/// The note over the right pane, which `1` then moves to the front, stayed
/// up: its timer looked for the pane by its old number.
#[gpui::test]
fn a_note_goes_after_its_pane_moved_to_the_front(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_0.jpg");
    h.keys("2");
    open_named(&mut h, "img_1.jpg");
    assert_eq!(h.read(|r| r.focused), 1);
    h.keys("home left");
    assert!(h.read(|r| r.panes[1].note.is_some()));
    h.keys("1");
    assert!(h.read(|r| r.panes[0].note.is_some()));
    h.cx.executor().advance_clock(Duration::from_secs(2));
    h.settle();
    assert!(h.read(|r| r.panes[0].note.is_none()));
}

/// A file new to the library before the book moved the book's number, and
/// the column went back to its usual width.
#[gpui::test]
fn a_rescan_keeps_the_width_of_a_books_column(cx: &mut TestAppContext) {
    let dir = TempDir::new("column-width");
    let src = dir.0.join("Pictures");
    picture(&src.join("a/1.png"), 32, 32, 1);
    comic(&src.join("b/vol.cbz"), (0..4).map(|k| png(60, 90, k * 40)));
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    open_named(&mut h, "vol.cbz");
    h.update(|r, cx| r.set_layout(0, Some(COLUMN), cx));
    h.settle();
    h.update(|r, cx| r.zoom_strip(0, 0.7, cx));
    let width = h.read(|r| r.strip_scale(0));
    assert!(width < 1.0);
    picture(&src.join("a/0.png"), 32, 32, 2);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&src.join("a/0.png"))).is_some());
    assert_eq!(h.read(|r| r.strip_scale(0)), width);
}

/// One book in two panes on different pages: each tick both noted theirs,
/// so the place changed back and forth for good. The pane turned last says
/// where reading goes on.
#[gpui::test]
fn one_book_in_two_panes_is_left_at_the_page_turned_last(cx: &mut TestAppContext) {
    let dir = TempDir::new("one-book-twice");
    let src = dir.0.join("Pictures");
    comic(&src.join("vol.cbz"), (0..6).map(|k| png(60, 90, k * 40)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let single = crate::book::Layout { vertical: false, ..COLUMN };
    open_named(&mut h, "vol.cbz");
    h.update(|r, cx| r.set_layout(0, Some(single), cx));
    h.keys("2");
    open_named(&mut h, "vol.cbz");
    h.update(|r, cx| r.set_layout(1, Some(single), cx));
    let page = |h: &mut Harness| {
        h.update(|r, _| r.note_book_pages(crate::app::now_secs()));
        assert!(!h.update(|r, _| r.note_book_pages(crate::app::now_secs())), "nothing was turned since");
        h.read(|r| r.lib.watch.values().next().map(|w| w.position))
    };
    h.keys("right right");
    assert_eq!(page(&mut h), Some(2.0));
    h.keys("tab right");
    assert_eq!(h.read(|r| (r.panes[0].page, r.panes[1].page)), (1, 2));
    assert_eq!(page(&mut h), Some(1.0));
}

/// Pages that cannot be read were decoded again at every scroll, and a
/// column of nothing else stayed black without a word.
#[gpui::test]
fn a_column_tries_a_broken_page_once_and_says_when_all_are(cx: &mut TestAppContext) {
    let dir = TempDir::new("broken-column");
    let src = dir.0.join("Pictures");
    let bad = || b"not a picture".to_vec();
    comic(&src.join("part.cbz"), [png(60, 90, 40), bad()].into_iter());
    comic(&src.join("whole.cbz"), [bad(), bad()].into_iter());
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "part.cbz");
    h.update(|r, cx| r.set_layout(0, Some(COLUMN), cx));
    let idle = |r: &Rosier| (r.test_strip_requests > 0 && r.panes[0].strip_loading.is_empty()).then_some(());
    assert!(h.wait_for(idle).is_some());
    let asked = h.read(|r| r.test_strip_requests);
    for _ in 0..3 {
        h.update(|r, cx| r.fill_strip(0, cx));
        assert!(h.wait_for(idle).is_some());
    }
    assert_eq!(h.read(|r| r.test_strip_requests), asked);
    assert!(h.read(|r| r.panes[0].error.is_none()), "its first page shows");
    let whole = h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with("whole.cbz"))).unwrap();
    h.update(|r, cx| r.open(whole, cx));
    h.update(|r, cx| r.set_layout(0, Some(COLUMN), cx));
    assert!(h.wait_for(|r| r.panes[0].error.as_ref().map(|_| ())).is_some());
    assert!(!h.update(|r, _| r.pane_layers(0, 800.0, 600.0).1), "the reason shows in place of the column");
}

/// Back at pages known to be broken, the column says so again: the error
/// went when a page in between was read, and nothing set it anew.
#[gpui::test]
fn a_column_says_again_that_its_pages_are_broken(cx: &mut TestAppContext) {
    let dir = TempDir::new("broken-end");
    let src = dir.0.join("Pictures");
    let pages = (0..12).map(|k| if k == 0 { png(60, 90, 40) } else { b"not a picture".to_vec() });
    comic(&src.join("vol.cbz"), pages);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "vol.cbz");
    h.update(|r, cx| r.set_layout(0, Some(COLUMN), cx));
    for _ in 0..2 {
        h.keys("end");
        assert!(h.wait_for(|r| r.panes[0].error.as_ref().map(|_| ())).is_some(), "at the end");
        h.keys("home");
        assert!(h.wait_for(|r| (r.panes[0].error.is_none() && !r.panes[0].strip.is_empty()).then_some(())).is_some());
    }
}

/// The first screen has no sidebar: Ctrl+B there hid it unseen, and the
/// library opened without it.
#[gpui::test]
fn the_first_screen_does_not_hide_the_sidebar(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    assert!(h.read(|r| r.screen == Screen::Onboarding && r.sidebar_visible));
    h.keys(if cfg!(target_os = "macos") { "cmd-b" } else { "ctrl-b" });
    assert!(h.read(|r| r.sidebar_visible));
}

/// With four panes the bar at the top lies over the upper two, and acts on
/// the focused one. A press on its fit button went on to the pane under it,
/// which took the focus, so the lower panes could never be set.
#[gpui::test]
fn the_top_bar_acts_on_the_focused_pane_whichever_it_lies_over(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.set_split(4, cx));
    let shown = h.read(|r| r.shown.clone());
    for ix in 0..4 {
        h.update(|r, cx| r.play_in_pane(ix, shown[ix + 1], cx));
    }
    let width = h.cx.update(|window, _| f32::from(window.viewport_size().width));
    let y = h.read(|r| r.titlebar_h) + 30.0;
    for ix in 0..4 {
        h.cx.simulate_mouse_move(point(px(width / 2.0), px(y)), None, Modifiers::none());
        // The fit button is the second of the bar, after the layout. Left of
        // the bar a click is on the pane there, so the focus is set each time.
        let opens = (0..60).map(|k| width / 2.0 - 240.0 + 8.0 * k as f32).find(|x| {
            h.update(|r, cx| {
                r.set_focus(ix);
                cx.notify();
            });
            h.cx.simulate_click(point(px(*x), px(y)), Modifiers::none());
            h.settle();
            h.read(|r| r.pane_menu.is_some_and(|m| m.1 == PaneMenu::Fit))
        });
        assert!(opens.is_some(), "pane {ix}: the fit button");
        assert_eq!(h.read(|r| (r.focused, r.pane_menu)), (ix, Some((ix, PaneMenu::Fit))), "the press stays on the bar");
        // The wheel over it does not step the pane under it either.
        let before: Vec<_> = h.read(|r| r.panes.iter().map(|p| p.current()).collect());
        h.cx.simulate_event(gpui::ScrollEvent {
            position: point(px(opens.unwrap()), px(y)),
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        assert_eq!(h.read(|r| r.panes.iter().map(|p| p.current()).collect::<Vec<_>>()), before);
        assert_eq!(h.read(|r| r.focused), ix, "the wheel stays on the bar");
        h.update(|r, cx| {
            r.pane_menu = None;
            r.show_info = false;
            cx.notify();
        });
        // The details button at the right end lies over the second pane.
        h.cx.simulate_click(point(px(width - 34.0), px(y)), Modifiers::none());
        h.settle();
        assert_eq!(h.read(|r| (r.show_info, r.focused)), (true, ix), "the details of the focused pane");
        h.update(|r, cx| {
            r.show_info = false;
            cx.notify();
        });
    }
}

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
    h.settle();
}

/// `lines` of the wheel at `at`.
fn wheel(h: &mut Harness, at: gpui::Point<gpui::Pixels>, lines: f32, modifiers: Modifiers) {
    h.cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(point(0.0, lines)),
        modifiers,
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    h.settle();
}

/// Pane 0's filmstrip, over the thumbnail two after the one shown.
fn over_the_strip(h: &mut Harness) -> gpui::Point<gpui::Pixels> {
    let ((x0, y0, w, ph), pos, n) = h.read(|r| (r.panes[0].rect, r.panes[0].pos, r.panes[0].items.len()));
    let slots = crate::ui_filmstrip::strip_slots(w, n);
    let (centre, _, _) = crate::ui_filmstrip::strip_window(pos, n, slots, 0.0);
    let top = h.read(|r| r.titlebar_h);
    point(px(x0 + w / 2.0 + ((pos + 2) as f32 - centre) * 62.0), px(top + y0 + ph - 108.0))
}

/// Going back picture by picture, each is decoded ahead as going on does,
/// and the one just left is still there for turning round.
#[gpui::test]
fn the_picture_before_is_decoded_ahead_when_going_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_4.jpg");
    assert!(h.wait_frame(0));
    let at = |r: &Rosier, by: isize| r.panes[0].items[(r.panes[0].pos as isize + by) as usize];
    assert!(h.wait_for(|r| r.panes[0].is_ready(at(r, 1)).then_some(())).is_some(), "opened, the next one");
    for _ in 0..3 {
        h.keys("left");
        assert!(h.wait_frame(0));
        assert!(h.wait_for(|r| r.panes[0].is_ready(at(r, -1)).then_some(())).is_some());
        assert!(h.read(|r| r.panes[0].is_ready(at(r, 1))), "the one just left");
    }
    let shown = h.read(|r| r.panes[0].ready.len());
    assert!(shown <= 3, "{shown} kept");
    h.keys("right");
    assert!(h.wait_for(|r| r.panes[0].is_ready(at(r, 1)).then_some(())).is_some(), "going on again");
}

/// The filmstrip faded out takes no click. The second click of a double
/// click on a tile landed on it, and another picture opened.
#[gpui::test]
fn a_hidden_filmstrip_takes_no_click(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert!(!h.read(|r| r.controls_visible(0)));
    let pos = h.read(|r| r.panes[0].pos);
    let at = over_the_strip(&mut h);
    press(&mut h, at, 1);
    assert_eq!(h.read(|r| r.panes[0].pos), pos);
}

/// A file dropped on what lies over a pane goes to the pane, and the side
/// buttons of the mouse work there too.
#[gpui::test]
fn drops_and_side_buttons_work_over_the_filmstrip(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let strip = over_the_strip(&mut h);
    h.cx.simulate_mouse_move(point(strip.x, strip.y - px(200.0)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_move(strip, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.strip_x.is_some()), "over the strip");
    let first = h.read(|r| r.panes[0].current());
    let (button, modifiers) = (gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward), Modifiers::none());
    h.cx.simulate_event(gpui::MouseDownEvent {
        button,
        position: strip,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    h.cx.simulate_event(gpui::MouseUpEvent { button, position: strip, modifiers, click_count: 1 });
    h.settle();
    assert_ne!(h.read(|r| r.panes[0].current()), first, "the side button");
    let other = h.read(|r| r.lib.path(*r.panes[0].items.last().unwrap()).unwrap().to_path_buf());
    let strip = over_the_strip(&mut h);
    h.cx.simulate_mouse_move(strip, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.strip_x.is_some()), "over the strip again");
    let shows = |r: &Rosier| r.panes[0].current().and_then(|i| r.lib.path(i)) == Some(other.as_path());
    assert!(!h.read(shows));
    let paths = gpui::ExternalPaths(vec![other.clone()].into());
    h.cx.simulate_event(gpui::FileDropEvent::Entered { position: strip, paths });
    h.settle();
    h.cx.simulate_event(gpui::FileDropEvent::Submit { position: strip });
    assert!(h.wait_for(|r| shows(r).then_some(())).is_some(), "the file dropped");
}

/// In a narrow window the fit menu opened from "…" replaces it. Left open,
/// "…" lay over the menu's first row.
#[gpui::test]
fn the_fit_menu_replaces_the_narrow_more_menu(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(480.0), px(700.0)));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.top_more = true;
        cx.notify();
    });
    h.settle();
    let y = h.read(|r| r.titlebar_h) + 81.0;
    let opened = (0..40).map(|k| 100.0 + 8.0 * k as f32).find(|x| {
        h.update(|r, cx| {
            r.top_more = true;
            cx.notify();
        });
        press(&mut h, point(px(*x), px(y)), 1);
        h.read(|r| r.pane_menu.is_some_and(|m| m.1 == PaneMenu::Fit))
    });
    assert!(opened.is_some(), "the fit button");
    assert!(!h.read(|r| r.top_more));
}

/// The focus moved by the wheel closes the menus of the pane it left. They
/// went on acting on that pane, or kept the keys without being drawn.
#[gpui::test]
fn menus_close_when_the_wheel_moves_the_focus(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    assert!(h.wait_frame(0));
    let second = h.read(|r| r.shown[2]);
    h.update(|r, cx| r.play_in_pane(1, second, cx));
    assert!(h.wait_frame(1));
    h.update(|r, cx| {
        r.set_focus(0);
        r.pane_menu = Some((0, PaneMenu::More));
        cx.notify();
    });
    let (x, y, w, ph) = h.read(|r| r.panes[1].rect);
    let at = point(px(x + w / 2.0), px(h.read(|r| r.titlebar_h) + y + ph * 0.6));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    wheel(&mut h, at, -1.0, Modifiers::none());
    assert_eq!(h.read(|r| r.focused), 1);
    assert_eq!(h.read(|r| r.pane_menu), None);
    assert!(!h.read(|r| r.menu_open()), "the keys are back");
}

/// Pressing another menu's button with one open opens that one. It took a
/// second press.
#[gpui::test]
fn another_menus_button_opens_it_at_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let width = h.cx.update(|window, _| f32::from(window.viewport_size().width));
    let y = h.read(|r| r.titlebar_h) + 30.0;
    h.cx.simulate_mouse_move(point(px(width / 2.0), px(y)), None, Modifiers::none());
    let at = |h: &mut Harness, open: fn(&Rosier) -> bool| {
        (0..60)
            .map(|k| width / 2.0 - 240.0 + 8.0 * k as f32)
            .find(|x| {
                h.update(|r, cx| {
                    r.close_menus();
                    cx.notify();
                });
                press(h, point(px(*x), px(y)), 1);
                h.read(open)
            })
            .expect("the button")
    };
    let fit = at(&mut h, |r| r.pane_menu.is_some_and(|m| m.1 == PaneMenu::Fit));
    let book = at(&mut h, |r| r.pane_menu.is_some_and(|m| m.1 == PaneMenu::Book));
    h.update(|r, cx| {
        r.close_menus();
        cx.notify();
    });
    press(&mut h, point(px(fit), px(y)), 1);
    press(&mut h, point(px(book), px(y)), 1);
    assert_eq!(h.read(|r| r.pane_menu), Some((0, PaneMenu::Book)), "one press");
    press(&mut h, point(px(book), px(y)), 1);
    assert_eq!(h.read(|r| r.pane_menu), None, "its own button closes it");
}

/// Two quick presses in the info panel stay there. The second was a double
/// click on the pane, which went full screen.
#[gpui::test]
fn two_presses_in_the_info_panel_do_not_go_full_screen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter i");
    assert!(h.wait_frame(0));
    let (x0, y0, w, _) = h.read(|r| r.panes[0].rect);
    let at = point(px(x0 + w - 100.0), px(h.read(|r| r.titlebar_h) + y0 + 90.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    let full = |h: &mut Harness| h.cx.update(|window, _| window.is_fullscreen());
    press(&mut h, at, 1);
    press(&mut h, at, 2);
    assert!(!full(&mut h), "in the panel");
    let beside = point(px(x0 + w / 3.0), at.y + px(60.0));
    press(&mut h, beside, 1);
    press(&mut h, beside, 2);
    assert!(full(&mut h), "on the picture it does");
}

/// With a dialog over the library, the wheel with Ctrl, a pinch and a press
/// at the scroll bar's place leave the tiles behind it alone.
#[gpui::test]
fn the_grid_behind_a_dialog_hears_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let size = h.cx.update(|window, _| window.viewport_size());
    let at = point(size.width / 2.0, size.height / 2.0);
    let ctrl = if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() };
    h.update(|r, cx| {
        r.tile_size = crate::theme::TILE_MAX;
        r.show_help = true;
        cx.notify();
    });
    h.settle();
    let tile = h.read(|r| r.tile_size);
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    wheel(&mut h, at, -3.0, ctrl);
    h.cx.simulate_event(gpui::PinchEvent { position: at, delta: -0.2, ..Default::default() });
    assert_eq!(h.read(|r| r.tile_size), tile);
    for k in 0..12 {
        let bar = point(size.width - px(8.0 + 2.0 * k as f32), size.height / 2.0);
        h.cx.simulate_mouse_down(bar, gpui::MouseButton::Left, Modifiers::none());
        assert_eq!(h.read(|r| r.scroll_drag), None, "{k}");
        h.cx.simulate_mouse_up(bar, gpui::MouseButton::Left, Modifiers::none());
        h.update(|r, cx| {
            r.show_help = true;
            cx.notify();
        });
    }
    h.update(|r, cx| {
        r.show_help = false;
        cx.notify();
    });
    wheel(&mut h, at, -3.0, ctrl);
    assert!(h.read(|r| r.tile_size) < tile, "without the dialog it does");
}

/// The bar and the × of picture in picture take no press while they are
/// faded out, where the window is moved.
#[gpui::test]
fn faded_out_pip_buttons_take_no_press(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let handle = h.read(|r| r.pip.unwrap());
    let mut pip = VisualTestContext::from_window(handle.into(), cx);
    pip.run_until_parked();
    let size = pip.update(|window, _| window.viewport_size());
    let shown = h.read(|r| r.panes[0].current());
    let mut presses = vec![point(size.width - px(22.0), px(22.0))];
    presses.extend((0..20).map(|k| point(size.width / 2.0 - px(100.0 - 10.0 * k as f32), size.height - px(28.0))));
    for at in presses {
        // The pointer has rested there until the bar went.
        pip.simulate_mouse_move(at, None, Modifiers::none());
        h.cx.update(|_, cx| {
            handle.update(cx, |pip, _, cx| {
                assert!(pip.hovered);
                pip.moved_at = Instant::now() - Duration::from_secs(60);
                cx.notify();
            })
        })
        .unwrap();
        pip.run_until_parked();
        pip.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        pip.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
        pip.run_until_parked();
        assert!(h.read(|r| r.pip.is_some()), "{at:?} closed it");
        assert_eq!(h.read(|r| (r.panes[0].current(), r.screen)), (shown, Screen::Split), "{at:?}");
    }
}

/// LIVE on a motion photo is clear of the bar at the top right, and a press
/// on it plays the motion and nothing else.
#[gpui::test]
fn live_plays_the_motion_and_nothing_else(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let mp4 = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4")).unwrap();
    let path = h.read(|r| r.lib.sources[0].path.join("PXL_live.MP.jpg"));
    std::fs::write(&path, crate::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.panes[0].has_motion.then_some(())).is_some());
    let (x0, y0, w, _) = h.read(|r| r.panes[0].rect);
    let top = h.read(|r| r.titlebar_h);
    // Down the right edge, where the chip is, until a press plays it.
    let mut played = false;
    for k in 0..14 {
        h.update(|r, cx| {
            r.panes[0].motion = None;
            r.show_info = false;
            cx.notify();
        });
        let at = point(px(x0 + w - 40.0), px(top + y0 + 16.0 + 6.0 * k as f32));
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        press(&mut h, at, 1);
        let (motion, info) = h.read(|r| (r.panes[0].motion.is_some(), r.show_info));
        assert!(!(motion && info), "{k}: LIVE is not the details button");
        played |= motion;
    }
    assert!(played, "LIVE can be pressed");
}

/// The speed menu of an upper pane of four stays below the bar at the top.
/// Its first row lay under the layout button, which opened over it.
#[gpui::test]
fn the_speed_menu_of_an_upper_pane_stays_below_the_top_bar(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(1280.0), px(764.0)));
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let movie = films.canonicalize().unwrap().join("movie.mkv");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&movie)).unwrap();
    h.update(|r, cx| {
        r.set_split(4, cx);
        r.play_in_pane(0, i, cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.set_focus(0);
        r.pane_menu = Some((0, PaneMenu::Speed));
        cx.notify();
    });
    let (x0, y0, w, ph) = h.read(|r| r.panes[0].rect);
    let top = h.read(|r| r.titlebar_h);
    let pill = (w - 24.0).clamp(120.0, 840.0);
    let x = x0 + f32::midpoint(w, pill) - 48.0 - 40.0;
    // The top row, wherever the menu starts, scrolled to its beginning.
    let middle = point(px(x), px(top + y0 + ph / 2.0));
    h.cx.simulate_mouse_move(middle, None, Modifiers::none());
    wheel(&mut h, middle, 50.0, Modifiers::none());
    assert_eq!(h.read(|r| r.pane_menu), Some((0, PaneMenu::Speed)));
    let row = (0..40).map(|k| 4.0 + 6.0 * k as f32).find(|y| {
        let at = point(px(x), px(top + y0 + y));
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        h.settle();
        assert!(!h.read(|r| r.layout_open && r.pane_menu.is_some() && *y > 56.0), "the layout over the speeds");
        h.update(|r, cx| {
            r.layout_open = false;
            r.pane_menu = Some((0, PaneMenu::Speed));
            cx.notify();
        });
        press(&mut h, at, 1);
        h.read(|r| r.panes[0].speed == 0.25)
    });
    assert!(row.is_some(), "0.25x can be picked");
}

/// A book whose last page cannot be shown is not finished. One finished in
/// picture in picture gets its check at once in the library under it.
#[gpui::test]
fn a_book_is_finished_once_its_last_page_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 90);
    crate::book::tests::zip_of(&dir.join("bad.cbz"), &[("1.png", &page), ("2.png", &page), ("3.png", b"no picture")]);
    comic(&dir.join("good.cbz"), (0..3).map(|_| page.clone()));
    h.update(|r, cx| r.rescan(cx));
    let dir = dir.canonicalize().unwrap();
    let bad = h.wait_for(|r| r.lib.find(&dir.join("bad.cbz"))).unwrap();
    let single = crate::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| r.play_in_pane(0, bad, cx));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    h.update(|r, cx| r.set_layout(0, Some(single), cx));
    // No tick between the key and the failed decode.
    h.keys("end");
    assert!(h.wait_for(|r| r.panes[0].error.is_some().then_some(())).is_some());
    h.update(|r, _| r.note_book_pages(1));
    assert!(!h.read(|r| r.lib.is_finished(bad)), "its last page never showed");
    let good = h.read(|r| r.lib.find(&dir.join("good.cbz"))).unwrap();
    h.update(|r, cx| r.play_in_pane(0, good, cx));
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|b| b.0 == good).then_some(())).is_some());
    h.keys("end");
    h.settle();
    assert!(h.update(|r, _| r.note_book_pages(1)), "a change to draw");
    assert!(h.read(|r| r.lib.is_finished(good)));
    assert!(!h.update(|r, _| r.note_book_pages(1)), "nothing new");
}

/// The filter for books shows in a library that has some. A book read to its
/// end has a check on its tile, and a click on the check takes it off while a
/// pane still stands on the last page.
#[gpui::test]
fn a_finished_book_has_a_check_that_a_click_takes_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let png = png(60, 90, 90);
    // Where the filter for books and the check on the first tile are drawn.
    // (gpui's debug_bounds is empty in a release build, which the CI tests.)
    let top = h.read(|r| r.titlebar_h);
    // The tiles start at the same height with a title bar and without, where
    // the search box takes a row over them.
    let (books, check) = (point(px(220.0), px(top + 43.0)), point(px(316.0), px(70.0)));
    assert!(!h.read(|r| r.lib.has_books()));
    h.cx.simulate_click(books, Modifiers::none());
    h.settle();
    assert_ne!(h.read(|r| r.kind), KindFilter::Books, "no book, no filter for them");
    h.update(|r, _| {
        r.kind = KindFilter::All;
        r.recompute_shown();
    });
    std::fs::create_dir_all(&dir).unwrap();
    crate::book::tests::zip_of(&dir.join("a.cbz"), &[("1.png", &png), ("2.png", &png), ("3.png", &png)]);
    h.update(|r, cx| r.rescan(cx));
    let path = dir.canonicalize().unwrap().join("a.cbz");
    let a = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.settle();
    h.cx.simulate_click(books, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.kind, r.shown.clone())), (KindFilter::Books, vec![a]));
    // Read to its end, then back to the library.
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    h.keys("end");
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.lib.is_finished(a)));
    h.keys("escape");
    h.settle();
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    h.cx.simulate_click(check, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.screen), Screen::Browse, "the click does not open the book");
    h.update(|r, _| r.note_book_pages(1));
    assert!(!h.read(|r| r.lib.is_finished(a)), "the pane on the last page does not put it back");
    // Nor does it with another pane at another page of the book.
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, a, cx);
    });
    assert!(h.wait_for(|r| r.panes[1].book.is_some().then_some(())).is_some());
    h.update(|r, _| r.lib.record_page(a, 2, 3, 2, true, 1));
    h.update(|r, cx| r.unfinish(a, cx));
    for _ in 0..2 {
        h.update(|r, _| r.note_book_pages(1));
    }
    assert!(!h.read(|r| r.lib.is_finished(a)), "two panes, one on the last page");
    h.update(|r, cx| r.set_split(1, cx));
    // A book of one page opened again is read again.
    let one = path.with_file_name("one.cbz");
    comic(&one, std::iter::once(png));
    h.update(|r, cx| r.rescan(cx));
    let one = h.wait_for(|r| r.lib.find(&one)).unwrap();
    for time in ["first", "after the mark was taken off"] {
        h.update(|r, cx| r.play_in_pane(0, one, cx));
        assert!(h.wait_for(|r| r.panes[0].book.as_ref().is_some_and(|b| b.0 == one).then_some(())).is_some());
        h.settle();
        h.update(|r, _| r.note_book_pages(1));
        assert!(h.read(|r| r.lib.is_finished(one)), "{time}");
        h.update(|r, cx| r.unfinish(one, cx));
        h.update(|r, _| r.note_book_pages(1));
        assert!(!h.read(|r| r.lib.is_finished(one)), "{time}");
    }
    let a = h.read(|r| r.lib.find(&path)).unwrap();
    // In private mode nothing is noted.
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    h.keys("home end");
    h.update(|r, cx| r.tick(cx));
    assert!(!h.read(|r| r.lib.is_finished(a)), "private");
}

/// Windows can hand over the last moves of a drag after the button came up.
/// They come without the button and off the slider, and closed the volume the
/// moment it was let go. A move made later closes it as ever.
#[gpui::test]
fn a_move_late_from_a_drag_leaves_the_volume_open(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let movie = films.canonicalize().unwrap().join("movie.mkv");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&movie)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let hold = |r: &mut Rosier, cx: &mut gpui::Context<Rosier>| {
        r.vol_open = Some(0);
        r.slider_held = Some("vol-0".into());
        cx.notify();
    };
    let (off, further) = (point(px(200.0), px(200.0)), point(px(210.0), px(210.0)));
    // The button up first, then the move that was on its way.
    h.update(hold);
    h.settle();
    h.cx.simulate_mouse_up(off, gpui::MouseButton::Left, Modifiers::none());
    assert_eq!(h.read(|r| r.slider_held.clone()), None);
    h.cx.simulate_mouse_move(further, None, Modifiers::none());
    assert_eq!(h.read(|r| r.vol_open), Some(0), "late from the drag");
    h.update(|r, _| r.slider_let_go = r.slider_let_go.map(|t| t - Duration::from_secs(1)));
    h.cx.simulate_mouse_move(off, None, Modifiers::none());
    assert_eq!(h.read(|r| r.vol_open), None, "the pointer moved on");
    // The move first, before the button up.
    h.update(hold);
    h.settle();
    h.cx.simulate_mouse_move(further, None, Modifiers::none());
    assert_eq!(h.read(|r| (r.vol_open, r.slider_held.clone())), (Some(0), None));
}

/// The screenshot tests' rest file takes the controls down at once, as
/// the pointer resting for the whole wait would.
#[gpui::test]
fn a_rest_takes_the_controls_down_at_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.cx.simulate_mouse_move(point(px(200.0), px(200.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.controls_visible(0)), "the pointer just moved");
    h.update(|r, cx| r.rest_pointer(cx));
    h.settle();
    assert!(!h.read(|r| r.controls_visible(0)));
    assert!(!h.read(|r| r.controls_shown));
}

/// The bottom bar stays up while the pointer rests on it, as the top bar
/// does: hiding it took a button's tooltip away while it was being read.
/// Off the bar, it hides once the pointer has rested.
#[gpui::test]
fn the_bar_stays_up_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.panes[0].rect);
    let rest = |h: &mut Harness| {
        h.update(|r, cx| {
            r.pointer_moved_at = std::time::Instant::now() - crate::app::CONTROLS_IDLE;
            cx.notify();
        });
        h.settle();
        h.read(|r| r.controls_visible(0))
    };
    // Over the picture first: the bar comes up, then the pointer goes onto
    // it (16 px off the bottom, 48 px tall), low enough to miss the star in
    // its middle, which opens a row of its own.
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph - 21.0)), None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.bar_hover), Some(0), "the pointer is on the bar");
    assert!(rest(&mut h), "resting on the bar keeps it up");
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.bar_hover), None);
    assert!(!rest(&mut h), "resting off the bar hides it");
}

/// A narrow window keeps every control: what the bars have no room for is
/// in their "…" menus, which close with Esc and keep the keys meanwhile.
#[gpui::test]
fn a_narrow_window_moves_controls_into_more_menus(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(400.0), px(600.0)));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let w = h.read(|r| r.panes[0].rect.2);
    assert!(!crate::ui_controls::bar_fits(false, false, w).0, "{w} px: the slideshow's controls go");
    for (open, name) in [(true, "bar"), (false, "top")] {
        h.update(|r, cx| {
            if open {
                r.pane_menu = Some((0, PaneMenu::More));
            } else {
                r.top_more = true;
            }
            cx.notify();
        });
        h.settle();
        assert!(h.read(|r| r.menu_open()), "{name}");
        assert!(h.read(|r| r.controls_visible(0)), "{name}: the controls stay up");
        let at = h.read(|r| r.panes[0].current());
        h.keys("right");
        assert_eq!(h.read(|r| r.panes[0].current()), at, "{name}: the keys stay with the menu");
        h.keys("escape");
        assert!(!h.read(|r| r.menu_open()), "{name}");
        assert_eq!(h.read(|r| r.screen), Screen::Split, "{name}: Esc closed only the menu");
    }
}

/// A picture dragged down onto the filmstrip keeps following the pointer,
/// and letting go over the strip ends the drag: the strip, over the pane,
/// keeps the pointer from the pane's own listeners.
#[gpui::test]
fn a_pan_drag_follows_the_pointer_over_the_filmstrip(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.panes[0].rect);
    h.update(|r, cx| {
        r.panes[0].zoom = 4.0;
        cx.notify();
    });
    h.settle();
    let (x, top) = (x0 + w / 2.0, y0 + ph / 3.0);
    // Controls up first, so the strip is there to go over.
    h.cx.simulate_mouse_move(point(px(x), px(top)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(top)), gpui::MouseButton::Left, Modifiers::none());
    let bottom = y0 + ph - 108.0;
    h.cx.simulate_mouse_move(point(px(x), px(bottom)), Some(gpui::MouseButton::Left), Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.strip_x.is_some()), "the pointer is over the strip");
    let pan = h.read(|r| r.panes[0].pan);
    assert!((pan.1 - (bottom - top)).abs() < 0.5, "the picture came along: {pan:?}");
    h.cx.simulate_mouse_up(point(px(x), px(bottom)), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.panes[0].drag.is_none()), "let go over the strip");
}

/// A page 800x1200: grey, with stripes 4 pixels wide that a page drawn
/// small loses.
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
        let (x, y, w, h) = self.read(|r| r.panes[0].rect);
        let at = (x + w / 2.0, y + h / 2.0 + self.read(|r| r.titlebar_h));
        self.cx.simulate_mouse_move(point(px(at.0), px(at.1)), None, Modifiers::none());
        self.cx.simulate_mouse_down(point(px(at.0), px(at.1)), gpui::MouseButton::Right, Modifiers::none());
        assert!(self.loupe_done(), "the magnifier is up");
        at
    }

    fn loupe_done(&mut self) -> bool {
        self.wait_for(|r| (r.loupe.as_ref()?.shown.is_some() && !r.loupe_busy()).then_some(())).is_some()
    }

    /// The darkest and the lightest blue the magnifier shows along a line
    /// through its middle, and how often that line crosses between them.
    fn loupe_line(&mut self) -> (u8, u8, usize) {
        self.read(|r| {
            let image = r.loupe.as_ref().unwrap().shown.as_ref().unwrap().0.clone();
            let size = image.size(0);
            let (w, h) = (i32::from(size.width) as usize, i32::from(size.height) as usize);
            let row = &image.as_bytes(0).unwrap()[h / 2 * w * 4..(h / 2 + 1) * w * 4];
            let v: Vec<u8> = row.chunks(4).map(|p| p[0]).collect();
            let turns = v.windows(2).filter(|p| (p[0] < 128) != (p[1] < 128)).count();
            (*v.iter().min().unwrap(), *v.iter().max().unwrap(), turns)
        })
    }
}

/// The right button held over a page shows what is under the pointer
/// larger and sharp, following it, until the button comes up (#325).
#[gpui::test]
fn the_right_button_magnifies_a_page_while_held(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = striped_page();
    let path = dir.join("one.cbz");
    crate::book::tests::zip_of(&path, &[("1.png", &page), ("2.png", &page), ("3.png", &page)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    let at_page = |h: &mut Harness| h.read(|r| (r.panes[0].page, r.panes[0].zoom, r.panes[0].pan));
    let single = crate::book::Layout { spread: false, rtl: false, vertical: false, cover: true };
    let spread = crate::book::Layout { spread: true, ..single };
    let column = crate::book::Layout { vertical: true, ..single };
    for (name, layout) in [("a page", single), ("two pages", spread), ("a column", column)] {
        h.update(|r, cx| {
            r.set_layout(0, Some(layout), cx);
            r.go_to_page(0, 1, cx);
        });
        assert!(
            h.wait_for(|r| (r.panes[0].on_screen() || !r.panes[0].strip.is_empty()).then_some(())).is_some(),
            "{name}"
        );
        let before = at_page(&mut h);
        let at = h.magnify();
        let (dark, light, turns) = h.loupe_line();
        assert!(dark < 60 && light > 195, "{name}: the stripes are sharp ({dark} to {light})");
        assert!(turns > 10, "{name}: {turns}");
        // It follows the pointer and keeps to the pane.
        let place = |h: &mut Harness| h.read(|r| r.loupe.as_ref().unwrap().shown.as_ref().unwrap().1);
        let first = place(&mut h);
        let right = Some(gpui::MouseButton::Right);
        h.cx.simulate_mouse_move(point(px(at.0 + 60.0), px(at.1 + 40.0)), right, Modifiers::none());
        assert!(h.loupe_done());
        assert_ne!(place(&mut h), first, "{name}: it follows");
        // The wheel changes how much larger, and turns no page.
        let zoom = h.read(|r| r.loupe_zoom);
        h.cx.simulate_event(gpui::ScrollEvent {
            position: point(px(at.0), px(at.1)),
            delta: gpui::ScrollDelta::Lines(point(0.0, 1.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        assert!(h.loupe_done());
        assert!(h.read(|r| r.loupe_zoom) > zoom, "{name}");
        h.cx.simulate_mouse_up(point(px(at.0), px(at.1)), gpui::MouseButton::Right, Modifiers::none());
        h.settle();
        assert!(h.read(|r| r.loupe.is_none()), "{name}: gone with the button");
        assert_eq!(at_page(&mut h), before, "{name}: the page is as it was");
        h.update(|r, _| r.loupe_zoom = zoom);
    }
}

/// A PDF page is drawn again for the magnifier, with more pixels than the
/// pane has of it, and a photo is read at the size it needs.
#[gpui::test]
fn the_magnifier_reads_the_page_again_for_its_size(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/slides.pdf");
    crate::book::tests::pdf_of(&path, 2);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    let long = |i: &gpui::RenderImage| i32::from(i.size(0).width).max(i32::from(i.size(0).height));
    let drawn = h.read(|r| long(r.panes[0].frame.as_ref().unwrap()));
    h.magnify();
    let read = h.read(|r| r.loupe.as_ref().unwrap().source_sizes());
    assert!(read.len() == 1 && read[0] >= drawn * 2, "{read:?} for a page drawn at {drawn}");
}

/// The pane under the magnifier taken away, the wheel turned right after
/// does not ask for it, and a right press on a video only focuses it.
#[gpui::test]
fn the_magnifier_goes_with_its_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    h.update(|r, cx| {
        let i = r.panes[0].current().unwrap();
        r.play_in_pane(1, i, cx);
    });
    assert!(h.wait_for(|r| r.panes[1].on_screen().then_some(())).is_some());
    let (x, y, w, ph) = h.read(|r| r.panes[1].rect);
    let top = h.read(|r| r.titlebar_h);
    let at = point(px(x + w / 2.0), px(y + ph / 2.0 + top));
    h.update(|r, cx| r.loupe_at(at, crate::viewer::loupe::HeldBy::Key, cx));
    assert!(h.loupe_done());
    h.update(|r, cx| {
        r.set_focus(0);
        r.set_split(1, cx);
        let turn = gpui::ScrollDelta::Lines(point(0.0, 1.0));
        assert!(!r.loupe_wheel(&turn, cx), "the wheel is the pane's again");
    });
    assert!(h.read(|r| r.loupe.is_none()));
}

/// A slideshow waits while its picture is magnified, and goes on after.
#[gpui::test]
fn a_slideshow_waits_for_the_magnifier(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    let first = h.read(|r| r.panes[0].current());
    h.keys("s");
    assert!(h.read(|r| r.panes[0].slideshow));
    let at = h.magnify();
    let time_up = |h: &mut Harness| {
        h.update(|r, cx| {
            r.panes[0].shown_at = Instant::now() - Duration::from_secs(90);
            r.tick(cx);
        });
        h.read(|r| r.panes[0].current())
    };
    assert_eq!(time_up(&mut h), first, "it moved on under the magnifier");
    assert!(h.read(|r| r.loupe.is_some()));
    h.cx.simulate_mouse_up(point(px(at.0), px(at.1)), gpui::MouseButton::Right, Modifiers::none());
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.panes[0].current()), first, "its time starts again");
    assert_ne!(time_up(&mut h), first);
}

/// Held over a picture that is not decoded yet, it is away until the
/// picture comes and then back.
#[gpui::test]
fn the_magnifier_waits_for_the_next_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    let (x, y, w, ph) = h.read(|r| r.panes[0].rect);
    let top = h.read(|r| r.titlebar_h);
    let at = point(px(x + w / 2.0), px(y + ph / 2.0 + top));
    h.update(|r, cx| r.loupe_at(at, crate::viewer::loupe::HeldBy::Key, cx));
    assert!(h.loupe_done());
    // As while the next one is being read.
    let shown = h.update(|r, cx| {
        let p = &mut r.panes[0];
        let shown = std::mem::replace(&mut p.shown_gen, 0);
        r.update_loupe(cx);
        assert!(r.loupe.as_ref().is_some_and(|l| l.shown.is_none()), "held, and nothing old is shown");
        shown
    });
    h.update(|r, cx| {
        r.panes[0].shown_gen = shown;
        r.update_loupe(cx);
    });
    assert!(h.loupe_done(), "back with the picture");
}

/// The picture-in-picture window closes with the key that opened it and
/// with Esc, pressed in it (#319).
#[gpui::test]
fn p_and_esc_close_picture_in_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    for key in ["p", "escape"] {
        h.update(|r, cx| r.toggle_pip(cx));
        let handle = h.wait_for(|r| r.pip).expect("it opens");
        let mut pip = VisualTestContext::from_window(handle.into(), cx);
        pip.run_until_parked();
        pip.simulate_keystrokes("space right");
        assert!(h.read(|r| r.pip.is_some()), "its other keys keep it open");
        pip.simulate_keystrokes(key);
        h.settle();
        assert!(h.wait_for(|r| r.pip.is_none().then_some(())).is_some(), "{key} closes it");
    }
}

/// With the settings in sync, what is set for one pane goes to every pane,
/// a new one included, and stops when the sync is off. Which panes are heard
/// stays their own.
#[gpui::test]
fn settings_in_sync_go_to_every_pane(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    h.update(|r, cx| {
        let i = r.panes[0].current().unwrap();
        r.play_in_pane(1, i, cx);
        r.set_focus(0);
        r.set_fit(0, Fit::Cover, cx);
    });
    let fits = |h: &mut Harness| h.read(|r| r.panes.iter().map(|p| p.fit).collect::<Vec<_>>());
    assert_eq!(fits(&mut h), [Fit::Cover, Fit::Contain], "each its own at first");
    h.keys("e");
    assert_eq!(fits(&mut h), [Fit::Cover, Fit::Cover], "the chosen pane's");
    // Set in either pane, with a key or from a menu.
    h.keys("= =");
    h.update(|r, cx| r.set_fit(1, Fit::Actual, cx));
    h.keys("m r");
    h.read(|r| {
        assert!(r.panes.iter().all(|p| p.fit == Fit::Actual));
        assert!(r.panes.iter().all(|p| p.interval == r.panes[0].interval));
        assert!(r.panes[0].interval > crate::pane::Pane::empty().interval);
        assert!(r.panes.iter().all(|p| p.mode(false) == r.panes[0].mode(false)));
        assert_ne!(r.panes[0].mode(false), crate::pane::Pane::empty().mode(false));
        assert_eq!(r.panes.iter().map(|p| p.muted).collect::<Vec<_>>(), [true, false], "sound is each pane's");
    });
    // The empty panes of a larger layout take them, not give theirs.
    h.keys("4");
    assert_eq!(fits(&mut h), [Fit::Actual; 4]);
    assert!(h.read(|r| r.session().sync_settings), "kept with the session");
    h.update(|r, _| r.set_focus(0));
    h.keys("e");
    h.update(|r, cx| r.set_fit(0, Fit::Cover, cx));
    assert_eq!(fits(&mut h)[..2], [Fit::Cover, Fit::Actual], "off again");
}

/// An empty pane takes the settings of the others and never gives its own,
/// also when it is the chosen one and nothing was shared yet: a layout made
/// larger with sync on already, or one restored with an empty pane chosen.
#[gpui::test]
fn an_empty_pane_does_not_reset_the_others_in_sync(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let mut h = Harness::open(cx, true);
    h.keys("right enter e");
    h.update(|r, cx| r.set_fit(0, Fit::Cover, cx));
    let fits = |h: &mut Harness| h.read(|r| r.panes.iter().map(|p| p.fit).collect::<Vec<_>>());
    h.keys("2");
    assert_eq!(h.read(|r| r.focused), 1, "the empty pane is chosen");
    assert_eq!(fits(&mut h), [Fit::Cover; 2]);
    h.update(|r, cx| {
        r.settings_shared = None;
        r.panes[1] = crate::pane::Pane::empty();
        cx.notify();
    });
    h.settle();
    assert_eq!(fits(&mut h), [Fit::Cover; 2], "as after a restart");
}

/// Pages of a folder opened in private mode, shown again when the play
/// order changes after the mode ended, stay out of the session, whether
/// the order was changed in that pane or came from another in sync.
#[gpui::test]
fn a_folder_opened_in_private_and_shuffled_after_stays_out_of_the_session(cx: &mut TestAppContext) {
    for sync in [false, true] {
        let mut h = Harness::open(cx, true);
        h.keys("right enter 2");
        h.update(|r, cx| {
            let i = r.panes[0].current().unwrap();
            r.play_in_pane(1, i, cx);
        });
        h.keys("ctrl-shift-n");
        h.update(|r, cx| {
            let i = r.panes[1].current().unwrap();
            r.play_in_pane(1, i, cx);
            r.toggle_book(1, cx);
        });
        h.keys("ctrl-shift-n");
        assert!(h.read(|r| !r.private && r.panes[1].layout.is_some() && r.panes[1].book.is_none()));
        assert!(h.read(|r| r.session().panes[1].is_none()));
        let ix = if sync {
            h.keys("e");
            0
        } else {
            1
        };
        h.update(|r, cx| {
            r.set_focus(ix);
            while !r.panes[ix].shuffle {
                r.cycle_play_order(ix, cx);
            }
        });
        h.settle();
        assert!(h.read(|r| r.panes[1].shuffle), "sync {sync}");
        assert!(h.read(|r| r.session().panes[1].is_none()), "not recorded, sync {sync}");
    }
}

/// In sync, a step by hand moves every pane on by one from where it is. A
/// slideshow moves only its own, and so does every step once sync is off.
#[gpui::test]
fn a_step_in_sync_moves_every_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    h.update(|r, cx| {
        let i = r.panes[0].current().unwrap();
        r.play_in_pane(1, i, cx);
        r.set_focus(0);
    });
    h.keys("home");
    let n = h.read(|r| r.panes[0].items.len());
    let m = h.read(|r| r.panes[1].items.len());
    assert!(n > 4 && m > 2 && m != n, "lists of two lengths: {n} and {m}");
    let at = |h: &mut Harness| h.read(|r| (r.panes[0].pos, r.panes[1].pos));
    h.update(|r, cx| r.go_to_end(1, false, cx));
    h.keys("right");
    assert_eq!(at(&mut h), (1, 0), "each its own at first");
    h.keys("e right");
    assert_eq!(at(&mut h), (2, 1), "both on by one, still one apart");
    h.keys("tab left");
    assert_eq!(at(&mut h), (1, 0), "from either pane");
    h.update(|r, cx| r.nav_button(true, cx));
    assert_eq!(at(&mut h), (2, 1));
    h.update(|r, cx| {
        r.panes[0].auto_step_next = true;
        r.advance(0, 1, cx);
    });
    assert_eq!(at(&mut h), (3, 1), "a slideshow keeps its own time");
    h.keys("end");
    assert_eq!(at(&mut h), (n - 1, m - 1));
    h.keys("home");
    assert_eq!(at(&mut h), (0, 0));
    // An empty pane has nothing to step.
    h.keys("4");
    h.update(|r, _| r.set_focus(0));
    h.keys("right");
    assert_eq!(at(&mut h), (1, 1));
    h.keys("e right");
    assert_eq!(at(&mut h), (2, 1), "off again");
}

/// Four panes on four pictures, each with a fit of its own; pane 2 focused.
fn four_panes(h: &mut Harness) {
    use crate::pane::Fit;
    open_named(h, "img_0.jpg");
    h.update(|r, cx| {
        let items = r.panes[0].items.clone();
        r.set_split(4, cx);
        for (ix, fit) in [Fit::Contain, Fit::Cover, Fit::Stretch, Fit::Actual].into_iter().enumerate() {
            // Past trip/day2/late.jpg, which is alone in its folder.
            r.play_in_pane(ix, items[ix + 1], cx);
            r.panes[ix].fit = fit;
        }
        r.set_focus(2);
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
        r.panes.iter().map(|p| (name(p), p.fit)).collect()
    })
}

/// Fewer panes and then more again: the ones away come back where they
/// were, on their pictures and with their settings. The one looked at alone
/// goes back to its own place, on the picture it went on to.
#[gpui::test]
fn panes_come_back_when_there_are_more_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let four = on_panes(&mut h);
    h.keys("2");
    assert_eq!(on_panes(&mut h), four[..2]);
    h.keys("4");
    assert_eq!(on_panes(&mut h), four, "4, 2, 4");
    for ix in 0..4 {
        assert!(h.wait_frame(ix), "pane {ix} shows its picture");
    }

    h.update(|r, _| r.set_focus(2));
    h.keys("1");
    assert_eq!(on_panes(&mut h), four[2..3]);
    h.keys("right");
    let mut moved = four.clone();
    moved[2] = on_panes(&mut h).remove(0);
    assert_ne!(moved, four);
    h.keys("4");
    assert_eq!(on_panes(&mut h), moved, "4, 1, 4");
    assert_eq!(h.read(|r| r.focused), 2, "still on the one looked at");

    // By way of two: pane 2 has no place there and stands in the first.
    h.keys("1 2");
    assert_eq!(on_panes(&mut h), [moved[2].clone(), moved[1].clone()]);
    h.keys("4");
    assert_eq!(on_panes(&mut h), moved, "4, 1, 2, 4");
}

/// A pane away follows its files through a rescan, and one whose files are
/// all gone comes back empty.
#[gpui::test]
fn panes_away_follow_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let four = on_panes(&mut h);
    let file =
        |h: &mut Harness, ix: usize| h.read(|r| r.lib.path(r.panes[ix].current().unwrap()).unwrap().to_path_buf());
    let last = file(&mut h, 3);
    let dir = file(&mut h, 0).parent().unwrap().to_path_buf();
    h.update(|r, _| r.set_focus(0));
    h.keys("1");
    let first = file(&mut h, 0);
    std::fs::copy(&first, dir.join("a_new.jpg")).unwrap();
    std::fs::remove_file(&last).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&dir.join("a_new.jpg"))).is_some());
    h.keys("4");
    let now = on_panes(&mut h);
    assert_eq!(now[..3], four[..3]);
    assert!(!now[3].0.is_empty() && now[3].0 != four[3].0, "what took its place: {}", now[3].0);
    assert_eq!(now[3].1, four[3].1);

    h.keys("1");
    std::fs::rename(&dir, h._dir.0.join("elsewhere")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&first).is_none().then_some(())).is_some());
    h.update(|r, cx| r.set_split(4, cx));
    assert!(h.read(|r| r.panes.iter().all(|p| p.source.is_none())));
}

/// A pane that was opened in private mode stays out of the session after it
/// was away, and one that was not stays in it. A slideshow goes on.
#[gpui::test]
fn panes_come_back_private_and_playing_as_they_were(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.update(|r, cx| {
        let i = r.panes[3].current().unwrap();
        r.panes[1].slideshow = true;
        r.toggle_private(cx);
        r.play_in_pane(3, i, cx);
        r.set_focus(0);
    });
    h.keys("1 4");
    let state = |r: &Rosier| r.panes.iter().map(|p| (p.opened_private, p.slideshow)).collect::<Vec<_>>();
    let want = [(false, false), (false, true), (false, false), (true, false)];
    assert_eq!(h.read(state), want, "in private mode");
    h.update(|r, cx| r.toggle_private(cx));
    h.keys("1 4");
    assert_eq!(h.read(state), want);
    assert_eq!(
        h.read(|r| r.session().panes.iter().map(Option::is_some).collect::<Vec<_>>()),
        [true, true, true, false]
    );
}

/// In sync, a pane coming back takes what the others were set to meanwhile.
#[gpui::test]
fn a_pane_coming_back_in_sync_takes_the_settings(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.keys("e 1");
    h.update(|r, cx| {
        r.panes[0].fit = Fit::Actual;
        cx.notify();
    });
    h.settle();
    h.keys("4");
    h.settle();
    assert!(h.read(|r| r.panes.iter().all(|p| p.fit == Fit::Actual)));
}

/// Opens a comic of six pages in pane 0 and a picture in pane 1.
fn a_comic_and_a_picture(cx: &mut TestAppContext) -> Harness {
    let dir = TempDir::new("comic-aside");
    let src = library(&dir.0);
    let page = std::fs::read(src.join("pngs/shot_0.png")).unwrap();
    comic(&src.join("books/one.cbz"), std::iter::repeat_n(page, 6));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let find = |h: &mut Harness, name: &str| h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with(name)));
    let (book, other) = (find(&mut h, "one.cbz").unwrap(), find(&mut h, "img_1.jpg").unwrap());
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, book, cx);
        r.play_in_pane(1, other, cx);
    });
    assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
    assert!(h.wait_frame(0) && h.wait_frame(1));
    h
}

/// A book that was away comes back at its page, at its last one and in
/// private mode too, where no place is noted.
#[gpui::test]
fn a_book_comes_back_at_the_page_it_was_on(cx: &mut TestAppContext) {
    for private in [false, true] {
        for end in [false, true] {
            let mut h = a_comic_and_a_picture(cx);
            h.update(|r, cx| {
                if private {
                    r.toggle_private(cx);
                }
                match end {
                    true => r.go_to_end(0, true, cx),
                    false => r.advance(0, 2, cx),
                }
                r.set_focus(1);
            });
            let page = h.read(|r| r.panes[0].page);
            assert!(page > 0);
            h.keys("1 2");
            assert!(h.wait_for(|r| r.panes[0].book.is_some().then_some(())).is_some());
            assert_eq!(h.read(|r| r.panes[0].page), page, "private: {private}, at the end: {end}");
        }
    }
}

/// So does a video, in its first seconds too, which are not noted.
#[gpui::test]
fn a_video_comes_back_where_it_was(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("video-aside");
    let src = library(&dir.0);
    let film = src.join("films/long.webm");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens/replaced/long.webm"), &film).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "img_0.jpg");
    let i = h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with("long.webm"))).unwrap();
    h.keys("2");
    h.update(|r, cx| r.play_in_pane(1, i, cx));
    assert!(h.wait_frame(1));
    h.keys("space tab");
    h.update(|r, _| r.seek_pane_by(1, 6.0));
    let at = |r: &Rosier| r.panes[1].video.as_ref().map(|v| v.status().0).filter(|&t| t > 5.0);
    let was = h.wait_for(at).expect("six seconds on");
    h.keys("1 2");
    let now = h.wait_for(at).expect("not from the start");
    assert!((now - was).abs() < 1.5, "{was} s before, {now} s now");
    assert!(h.read(|r| r.panes[1].paused));
}

/// Away again before mpv has read the file, it still comes back there.
#[gpui::test]
fn a_video_put_away_twice_keeps_its_place(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("video-twice");
    let src = library(&dir.0);
    let film = src.join("films/long.webm");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens/replaced/long.webm"), &film).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "img_0.jpg");
    let i = h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with("long.webm"))).unwrap();
    h.keys("2");
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.play_in_pane(1, i, cx);
    });
    assert!(h.wait_frame(1));
    h.keys("space tab");
    h.update(|r, _| r.seek_pane_by(1, 30.0));
    let at = |r: &Rosier| r.panes[1].video.as_ref().map(|v| v.status().0).filter(|&t| t > 5.0);
    let was = h.wait_for(at).unwrap();
    h.update(|r, cx| {
        for n in [1, 2, 1, 2] {
            r.set_split(n, cx);
        }
    });
    let now = h.wait_for(at).expect("not from the start");
    assert!((now - was).abs() < 1.5, "{was} s before, {now} s now");
    // Sent back by the user before it is there, it is to come back there.
    let back = h.update(|r, cx| {
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.seek_pane_by(1, -10.0);
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.panes[1].back_at.as_ref().map(|b| b.at)
    });
    assert!(back.is_some_and(|at| (at - (was - 10.0)).abs() < 1.5), "{was} s less 10, {back:?}");
}

/// A shuffled folder read as pages comes back in the order it was in, and
/// off shuffle it has its own order again.
#[gpui::test]
fn a_shuffled_pane_comes_back_in_its_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let spread = crate::book::Layout { spread: true, vertical: false, ..Default::default() };
    h.update(|r, cx| {
        r.panes[1].shuffle = true;
        r.set_layout(1, Some(spread), cx);
        r.set_focus(0);
    });
    let orders = |r: &Rosier| (r.panes[1].items.clone(), r.panes[1].unshuffled.clone(), r.panes[1].pos);
    let was = h.read(orders);
    assert!(was.1.is_some());
    h.keys("1 4");
    assert_eq!(h.read(orders), was);
}

/// A column of tall pages comes back at the very place, a folder's too.
/// Taken at guessed heights, the offset led to a later page.
#[gpui::test]
fn a_column_comes_back_where_it_was_scrolled(cx: &mut TestAppContext) {
    for book in [true, false] {
        let dir = TempDir::new("tall");
        let src = library(&dir.0);
        let tall = src.join("tall");
        let page = tall.join("p0.png");
        for k in 0..5u8 {
            picture(&tall.join(format!("p{k}.png")), 60, 900, k * 40);
        }
        comic(&src.join("books/tall.cbz"), std::iter::repeat_n(std::fs::read(&page).unwrap(), 5));
        let mut h = Harness::open_in(cx, dir, vec![src]);
        let name = if book { "tall.cbz" } else { "p0.png" };
        let i = h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with(name))).unwrap();
        h.update(|r, cx| {
            r.set_split(2, cx);
            r.play_in_pane(0, i, cx);
        });
        assert!(h.wait_frame(0));
        h.update(|r, cx| r.play_in_pane(1, 0, cx));
        h.update(|r, cx| r.set_layout(0, Some(COLUMN), cx));
        assert!(h.wait_for(|r| (r.panes[0].strip.len() >= 2).then_some(())).is_some());
        h.update(|r, cx| {
            r.scroll_strip(0, 900.0, cx);
            r.set_focus(1);
        });
        let at = |r: &Rosier| (r.panes[0].pos, r.panes[0].page, r.panes[0].scroll);
        let was = h.read(at);
        assert!(was.2 > 500.0, "{was:?}");
        h.keys("1 2");
        assert!(h.wait_for(|r| (!r.panes[0].strip.is_empty()).then_some(())).is_some());
        assert_eq!(h.read(at), was, "book: {book}");
    }
}

/// The file shown is deleted with one before it: the next one shows, not the
/// one after that. In a pane on screen and in one that is away.
#[gpui::test]
fn the_next_file_takes_the_place_of_one_deleted_with_others(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_3.jpg");
    let i = h.read(|r| r.panes[0].current().unwrap());
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, i, cx);
        r.set_split(1, cx);
    });
    let dir = h.read(|r| r.lib.path(i).unwrap().parent().unwrap().to_path_buf());
    for name in ["img_0.jpg", "img_3.jpg"] {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&dir.join("img_0.jpg")).is_none().then_some(())).is_some());
    h.keys("2");
    let on = on_panes(&mut h);
    assert_eq!((&*on[0].0, &*on[1].0), ("img_4.jpg", "img_4.jpg"));
    // With a new one before it as well, in the same rescan.
    std::fs::remove_file(dir.join("img_1.jpg")).unwrap();
    std::fs::remove_file(dir.join("img_4.jpg")).unwrap();
    for name in ["img_00.jpg", "img_01.jpg", "img_02.jpg"] {
        picture(&dir.join(name), 20, 20, 9);
    }
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&dir.join("img_4.jpg")).is_none().then_some(())).is_some());
    let on = on_panes(&mut h);
    assert_eq!((&*on[0].0, &*on[1].0), ("img_5.jpg", "img_5.jpg"));
}

/// A book taken away before its pages are listed has no page to come back
/// to but the one noted in the library.
#[test]
fn a_book_put_away_as_it_opens_notes_no_page() {
    let mut p = crate::pane::Pane::at_place(0);
    p.put_away(Some("/x/a.cbz".into()));
    assert!(p.back_at.is_none());
    p.put_away(Some("/x/a.png".into()));
    assert!(p.back_at.is_some(), "a picture can be in a column");
}

/// The file of a pane that is away is deleted: the one that takes its place
/// starts from its own beginning.
#[gpui::test]
fn a_place_goes_with_its_file(cx: &mut TestAppContext) {
    let mut h = a_comic_and_a_picture(cx);
    h.update(|r, cx| {
        r.advance(0, 2, cx);
        r.set_focus(1);
        r.set_split(1, cx);
    });
    let path = h.read(|r| r.lib.entries.iter().find(|e| e.kind == crate::media::Kind::Book).unwrap().path.clone());
    let other = path.with_file_name("zz_next.cbz");
    std::fs::rename(&path, &other).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&other).and(r.lib.find(&path).is_none().then_some(()))).is_some());
    h.keys("2");
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(h.read(|r| r.panes[0].page), 0);
}

/// With zoom and settings in sync, a step of every pane keeps the zoom. Each
/// took the view of another that was just set back for its next picture.
#[gpui::test]
fn a_step_in_sync_keeps_the_zoom_in_sync(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.keys("y e");
    h.update(|r, cx| r.zoom_pane(0, 2.0, (0.0, 0.0), cx));
    for key in ["right", "right", "left", "end", "home"] {
        h.update(|r, cx| {
            // Nothing decoded ahead, as on quick steps.
            for p in &mut r.panes {
                p.clear_ready();
            }
            match key {
                "right" => r.step_by_hand(0, 1, cx),
                "left" => r.step_by_hand(0, -1, cx),
                _ => r.end_by_hand(0, key == "end", cx),
            }
        });
        assert!(h.wait_for(|r| r.panes.iter().all(|p| p.on_screen()).then_some(())).is_some());
        assert_eq!(h.read(|r| r.panes.iter().map(|p| p.zoom).collect::<Vec<_>>()), [2.0; 4], "{key}");
    }
}

/// However the viewer comes back from the library, a slideshow counts from
/// then: 1, 2 or 4, a picture chosen for another pane, or P.
#[gpui::test]
fn a_slideshow_counts_from_the_return_however_it_comes(cx: &mut TestAppContext) {
    for way in ["2", "4", "choose", "p"] {
        let mut h = Harness::open(cx, true);
        four_panes(&mut h);
        h.keys("2");
        h.update(|r, _| r.panes[0].slideshow = true);
        h.keys("escape");
        let was = h.read(|r| r.panes[0].current());
        h.update(|r, _| r.panes[0].shown_at = Instant::now() - Duration::from_secs(60));
        match way {
            "choose" => h.update(|r, cx| r.play_in_pane(1, 0, cx)),
            _ => h.keys(way),
        }
        h.update(|r, cx| r.tick(cx));
        assert_eq!(h.read(|r| r.panes[0].current()), was, "{way}");
    }
}

/// Home and End leave alone a pane already there: loaded again, a video lost
/// its tracks and A-B loop.
#[gpui::test]
fn an_end_already_reached_is_not_loaded_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.keys("e");
    for key in ["home", "end"] {
        h.keys(key);
        let before = h.read(|r| r.panes.iter().map(|p| p.generation).collect::<Vec<_>>());
        h.keys(key);
        assert_eq!(h.read(|r| r.panes.iter().map(|p| p.generation).collect::<Vec<_>>()), before, "{key}");
    }
}

/// Page Down over the only video of a folder moves nothing there, but the
/// panes in sync with it still go on.
#[gpui::test]
fn a_page_step_from_a_lone_video_moves_the_panes_in_sync(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("lone-video");
    let src = library(&dir.0).canonicalize().unwrap();
    let films = src.join("films");
    std::fs::create_dir_all(&films).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), films.join("only.webm"))
        .unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "img_0.jpg");
    let film = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("films/only.webm"))).unwrap();
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(1, film, cx);
        r.set_focus(1);
    });
    // Paused: played to its end on a slow computer, it starts over.
    h.keys("space");
    assert!(h.wait_frame(1));
    h.update(|r, _| r.panes[1].time.1 = 2.0);
    let state = |h: &mut Harness| h.read(|r| (r.panes[0].pos, r.panes[1].generation));
    let (pos, film) = state(&mut h);
    h.keys("pagedown");
    assert_eq!(state(&mut h), (pos, film), "alone, it has nowhere to go");
    h.keys("e pagedown");
    assert_eq!(state(&mut h), (pos + 1, film));
    h.keys("pageup");
    assert_eq!(state(&mut h), (pos, film));
}

/// X does the same for as long as it is down. A page turned meanwhile shows
/// in it, and leaving the viewer takes it away.
#[gpui::test]
fn x_holds_the_magnifier_up(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    let (x, y, w, ph) = h.read(|r| r.panes[0].rect);
    h.cx.simulate_mouse_move(point(px(x + w / 2.0), px(y + ph / 2.0)), None, Modifiers::none());
    let press = |h: &mut Harness, down: bool| {
        let keystroke = gpui::Keystroke::parse("x").unwrap();
        if down {
            h.cx.simulate_event(gpui::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false });
        } else {
            h.cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }
        h.settle();
    };
    press(&mut h, true);
    assert!(h.loupe_done(), "up while X is down");
    // A move with no button pressed keeps it.
    h.cx.simulate_mouse_move(point(px(x + w / 2.0 + 20.0), px(y + ph / 2.0)), None, Modifiers::none());
    assert!(h.loupe_done());
    let before = h.read(|r| r.loupe.as_ref().unwrap().shown.as_ref().unwrap().0.id);
    h.keys("right");
    h.update(|r, cx| r.tick(cx));
    assert!(h.wait_for(|r| r.panes[0].on_screen().then_some(())).is_some());
    h.update(|r, cx| r.tick(cx));
    assert!(h.loupe_done(), "still up on the next picture");
    assert_ne!(h.read(|r| r.loupe.as_ref().unwrap().shown.as_ref().unwrap().0.id), before);
    press(&mut h, false);
    assert!(h.read(|r| r.loupe.is_none()), "gone with the key");
    press(&mut h, true);
    assert!(h.loupe_done());
    h.keys("escape");
    assert!(h.read(|r| r.loupe.is_none()), "not over the library");
}

/// A video whose name ends in a bare `_360` or `_180` opens looked around
/// in only when it has the shape of a VR video (#309): an ordinary 360p one
/// was bent. Paused or not, the frame after the first shows it so.
#[gpui::test]
fn a_name_ending_in_360_is_vr_only_in_the_shape_of_one(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&dir).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let (flat, wide) = (root.join("fixtures/clip.webm"), root.join("screens/sphere/stage_180_LR.webm"));
    for (from, name) in [(&flat, "DASH_360.webm"), (&wide, "city_360.webm"), (&flat, "flat_180_LR.webm")] {
        std::fs::copy(from, dir.join(name)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    use crate::sphere::Cover;
    for paused in [false, true] {
        for (name, cover) in [
            ("DASH_360.webm", None),
            ("city_360.webm", Some(Cover::Full)),
            // Said plainly, it is VR whatever its shape.
            ("flat_180_LR.webm", Some(Cover::Half)),
        ] {
            let path = dir.join(name);
            let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
            h.update(|r, cx| {
                // Again and again: on a slow computer the two seconds were
                // over first, and the next video took the pane.
                r.panes[0].repeat_one = true;
                r.play_in_pane(0, i, cx);
                r.panes[0].paused = paused;
                if let Some(v) = &r.panes[0].video {
                    v.set_paused(paused);
                }
            });
            assert!(
                h.wait_for(|r| {
                    let p = &r.panes[0];
                    (p.shown_gen == p.generation && p.frame.is_some() && p.sphere_named.is_none()).then_some(())
                })
                .is_some(),
                "{name} shows, paused: {paused}"
            );
            assert_eq!(h.read(|r| r.panes[0].sphere.map(|m| m.cover)), cover, "{name}, paused: {paused}");
        }
    }
}

/// A move that comes in at a point outside the window in the middle of a
/// drag is left out: on the Windows runner one came at the screen's (0, 0)
/// while the pointer itself stayed on its path, and the turn or pan
/// stopped at its limit on the way there did not come back on the way
/// back. The drag goes on from the last point inside.
#[gpui::test]
fn regression_a_drag_leaves_out_a_move_outside_the_window(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    // A 180° view (V steps 360°, 180° 3D, 360° 3D, then 180°), turned
    // right: a turn further right stops at the filmed half's edge.
    h.keys("v v v v");
    assert_eq!(h.read(|r| r.panes[0].sphere.map(|m| m.cover)), Some(crate::sphere::Cover::Half));
    h.update(|r, cx| {
        r.panes[0].sphere_view.yaw = 20.0;
        cx.notify();
    });
    h.settle();
    let (x0, y0, w, ph) = h.read(|r| r.panes[0].rect);
    let (x, y) = (x0 + w / 2.0, y0 + ph / 2.0);
    let left = Some(gpui::MouseButton::Left);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
    h.settle();
    // Straight up, with one move at the window's corner on the way.
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(x), px(y - 30.0)), left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(-40.0), px(-40.0)), left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(x), px(y - 150.0)), left, Modifiers::none());
    h.settle();
    let yaw = h.read(|r| r.panes[0].sphere_view.yaw);
    assert!((yaw - 20.0).abs() < 1e-3, "a drag straight up does not turn sideways: yaw {yaw}");
    assert!(h.read(|r| r.panes[0].sphere_view.pitch) < -3.0, "and it tilts");
    h.cx.simulate_mouse_up(point(px(x), px(y - 150.0)), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
}

/// A drag whose last moves never came, only the release: the view goes
/// to where the button was let go. On the Windows runner the last two of
/// five moves did not arrive before the release, and the view stopped
/// short of the drag.
#[gpui::test]
fn regression_a_drag_ends_where_the_button_is_let_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("v v v v");
    h.settle();
    let (x0, y0, w, ph) = h.read(|r| r.panes[0].rect);
    let (x, y) = (x0 + w / 2.0, y0 + ph / 2.0);
    let left = Some(gpui::MouseButton::Left);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(x), px(y - 30.0)), left, Modifiers::none());
    h.settle();
    let short = h.read(|r| r.panes[0].sphere_view.pitch);
    h.cx.simulate_mouse_up(point(px(x), px(y - 150.0)), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    let mut whole = crate::sphere::View::default();
    whole.drag(0.0, -150.0, w);
    let pitch = h.read(|r| r.panes[0].sphere_view.pitch);
    assert!(
        (pitch - whole.pitch).abs() < 1e-3,
        "{pitch} after the release, {short} at the last move, {} the whole drag",
        whole.pitch
    );
    assert!(h.read(|r| r.panes[0].drag.is_none()));
}

/// The filmstrip over a picture: clicking a thumbnail shows that picture,
/// and the strip follows it.
#[gpui::test]
fn clicking_a_filmstrip_thumbnail_shows_that_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let ((x0, y0, w, ph), pos, n) = h.read(|r| (r.panes[0].rect, r.panes[0].pos, r.panes[0].items.len()));
    // Controls up, then onto the thumbnail two after the current one.
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    let slots = crate::ui_filmstrip::strip_slots(w, n);
    let (centre, _, _) = crate::ui_filmstrip::strip_window(pos, n, slots, 0.0);
    let k = pos + 2;
    // A thumbnail at rest: centred on its slot, its middle 108 px above the
    // pane's bottom (bar 16 + 48 + 10, strip padding 6, half of 56).
    let at = point(px(x0 + w / 2.0 + (k as f32 - centre) * 62.0), px(y0 + ph - 108.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.strip_x.is_some()), "the pointer is over the strip");
    h.cx.simulate_click(at, Modifiers::none());
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].pos), k);
    assert_eq!(h.read(|r| r.panes[0].current()), h.read(|r| Some(r.panes[0].items[k])));
    // A click is not a step of the slideshow: no fade.
    assert!(h.read(|r| r.panes[0].fade_from.is_none()));
}

/// A strip that stops being drawn under the pointer (the folder down to one
/// picture here) lets go of it: it does not slide on, and the controls can
/// hide.
#[gpui::test]
fn the_filmstrip_lets_go_of_the_pointer_when_it_goes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.panes[0].rect);
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    // On the strip's very right end.
    let slots = h.read(|r| crate::ui_filmstrip::strip_slots(w, r.panes[0].items.len()));
    let glass_w = slots as f32 * 62.0 - 6.0 + 20.0;
    let at = point(px(x0 + f32::midpoint(w, glass_w) - 10.0), px(y0 + ph - 108.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.strip_x.is_some(), r.strip_edge.0)), (true, 1), "resting on the end");
    h.update(|r, cx| {
        r.panes[0].items.truncate(1);
        r.panes[0].pos = 0;
        cx.notify();
    });
    h.settle();
    assert_eq!(h.read(|r| (r.strip_x, r.strip_edge.0)), (None, 0));
}

/// Holding the interval's + steps on until let go, and letting go adds no
/// extra step; pressed again quickly, it does not step twice as fast.
#[gpui::test]
fn holding_the_interval_steps_once_per_beat(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let secs = |h: &mut Harness| h.read(|r| r.panes[0].interval.as_secs());
    let start = secs(&mut h);
    // Pressed, let go and pressed again within the first moment.
    h.update(|r, cx| r.hold_interval(0, 1, cx));
    h.update(|r, _| r.interval_held = None);
    h.update(|r, cx| r.hold_interval(0, 1, cx));
    h.cx.executor().advance_clock(Duration::from_millis(400 + 110 * 4 + 50));
    h.settle();
    let stepped = secs(&mut h) - start;
    assert!((4..=5).contains(&stepped), "one press repeating: {stepped} steps");
    assert!(h.read(|r| r.interval_repeated), "its click then adds nothing");
}

/// Sliding the filmstrip far keeps only the strip's own thumbnails marked
/// as on screen: the ones slid past may be let go again.
#[gpui::test]
fn the_filmstrip_keeps_only_its_own_thumbnails_on_screen(cx: &mut TestAppContext) {
    // A folder far longer than the strip.
    let dir = TempDir::new("app");
    let src = dir.0.join("Pictures");
    for i in 0..60u8 {
        picture(&src.join(format!("long/p_{i:02}.jpg")), 32, 24, i.wrapping_mul(4));
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.wait_for(|r| (r.lib.entries.len() >= 60).then_some(()));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let n = h.read(|r| r.panes[0].items.len());
    // Every position in turn, as sliding the strip would show them.
    for pos in 0..n {
        h.update(|r, cx| {
            let p = r.panes[0].pos;
            r.strip_shift = (0, p, pos as f32 - p as f32);
            cx.notify();
        });
        h.settle();
    }
    let (visible, wanted) = h.read(|r| (r.thumbs.visible.len(), r.thumbs.wanted.len()));
    assert!(n >= 60);
    assert!(visible <= 17, "{visible} thumbnails held as on screen");
    assert!(wanted <= 17, "{wanted} thumbnails asked for");
}

#[gpui::test]
fn picture_in_picture_opens_and_closes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("p");
    assert!(h.read(|r| r.pip.is_none()), "nothing playing: no PiP");
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    assert!(h.read(|r| r.pip.is_some()));
    // With PiP open, the library stays up and picks go to the PiP panes.
    h.update(|r, cx| r.show_library_for_pip(cx));
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    h.keys("right enter");
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    assert_eq!(h.read(|r| r.panes[0].current()), h.read(|r| r.selected));
    h.keys("p");
    assert!(h.read(|r| r.pip.is_none()));
}

/// Picture in picture opened from the library after a restart, before the
/// player was shown. The panes the session restored load for it, instead
/// of a black window.
#[gpui::test]
fn pip_opened_from_a_restored_library_shows_the_panes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.go_browse(None, cx));
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.panes[0].source.as_ref().map(|_| ())).is_some(), "the pane is restored");
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    h.keys("p");
    assert!(h.wait_for(|r| r.pip.map(|_| ())).is_some(), "picture in picture opens");
    assert!(h.wait_frame(0), "its pane shows its picture");
}

/// A pane the main window has not laid out (picture in picture opened from
/// the library) still lets each new frame go up once the one before is
/// drawn in picture in picture.
#[gpui::test]
fn pip_draws_frames_of_a_pane_never_laid_out(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let pip = h.read(|r| r.pip.unwrap());
    h.update(|r, cx| r.show_library_for_pip(cx));
    h.settle();
    h.update(|r, cx| {
        r.panes[0].rect = (0.0, 0.0, 1.0, 1.0);
        let generation = r.panes[0].generation;
        r.panes[0].shown_gen = generation;
        r.panes[0].frame_drawn.set(false);
        assert!(r.on_video(0, generation, video_frame(4), cx));
        assert!(r.panes[0].frame_waiting.is_some());
    });
    for _ in 0..3 {
        h.cx.update(|_, cx| pip.update(cx, |_, window, _| window.refresh()).unwrap());
        h.settle();
        h.update(|r, _| r.panes[0].rect = (0.0, 0.0, 1.0, 1.0));
    }
    assert!(h.read(|r| r.panes[0].frame_waiting.is_none()), "the frame that waited went up");
}

#[gpui::test]
fn regression_frame_waiting_while_only_pip_draws_goes_up(cx: &mut TestAppContext) {
    // The library in the main window and the video in PiP: only PiP draws
    // the pane. A frame that waited for the one before to be drawn went up
    // only from the main window's drawing, so a paused video in PiP stayed
    // a frame behind for good.
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("p");
    let pip = h.read(|r| r.pip.unwrap());
    h.update(|r, cx| r.show_library_for_pip(cx));
    h.settle();
    h.update(|r, cx| {
        let generation = r.panes[0].generation;
        r.panes[0].shown_gen = generation;
        r.panes[0].frame_drawn.set(false);
        assert!(r.on_video(0, generation, video_frame(4), cx));
        assert!(r.panes[0].frame_waiting.is_some(), "the frame before is not drawn: this one waits");
    });
    for _ in 0..3 {
        h.cx.update(|_, cx| pip.update(cx, |_, window, _| window.refresh()).unwrap());
        h.settle();
    }
    assert!(h.read(|r| r.panes[0].frame_drawn.get() || r.panes[0].frame_waiting.is_none()), "PiP drew the pane");
    assert!(h.read(|r| r.panes[0].frame_waiting.is_none()), "the frame that waited went up");
    assert_eq!(h.read(|r| r.panes[0].frame.as_ref().map(|f| i32::from(f.size(0).width))), Some(4));
}

/// The A-B button puts a loop over the whole video, with A and B marks on
/// the seek bar; dragged in, they set the loop's ends (kept apart and
/// inside the video), and the button again takes the loop away.
#[gpui::test]
fn the_ab_button_puts_marks_to_drag_then_takes_them_away(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clips = clips.canonicalize().unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), clips.join("a.webm"))
        .unwrap();
    h.update(|r, cx| r.folders_picked(Vec::new(), cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(clips.clone()), cx));
    h.keys("enter");
    let dur = h.wait_for(|r| Some(r.panes[0].video.as_ref()?.status().1).filter(|&d| d > 0.0)).unwrap();
    let note = |h: &mut Harness| h.read(|r| r.note_over(0)).unwrap_or_default();
    // The whole video, by the longer of mpv's length and the one last
    // noted: a seek to the end, clamped to the latter, is not past B.
    let whole = |r: &Rosier| Some((0.0, r.panes[0].time.1.max(r.panes[0].video.as_ref().unwrap().status().1)));
    h.update(|r, cx| r.toggle_ab(0, cx));
    assert_eq!(h.read(|r| r.panes[0].ab), h.read(whole), "over the whole video");
    assert_eq!(note(&mut h), "Drag A and B on the seek bar to set the loop");
    // A dragged in to a quarter, B to three quarters.
    h.update(|r, cx| {
        r.drag_ab(0, false, 0.25, cx);
        r.drag_ab(0, true, 0.75, cx);
        r.ab_dropped(0, cx);
    });
    let (a, b) = h.read(|r| r.panes[0].ab).unwrap();
    assert!((a - dur * 0.25).abs() < 0.01 && (b - dur * 0.75).abs() < 0.01, "{a:?} {b:?}");
    assert!(note(&mut h).starts_with("Loop 0:00 to "));
    // B dragged past A stops short of it.
    h.update(|r, cx| r.drag_ab(0, true, 0.0, cx));
    let (a, b) = h.read(|r| r.panes[0].ab).unwrap();
    assert!((b - a - crate::pane::AB_MIN).abs() < 1e-9 || b >= dur);
    h.update(|r, cx| r.toggle_ab(0, cx));
    assert_eq!((h.read(|r| r.panes[0].ab), note(&mut h)), (None, "Loop off".to_string()));
    // A seek before A keeps the loop (playback comes to it); one past B,
    // where mpv would play on to the end, ends it.
    h.update(|r, cx| {
        r.toggle_ab(0, cx);
        r.drag_ab(0, false, 0.25, cx);
        r.drag_ab(0, true, 0.5, cx);
        r.ab_dropped(0, cx);
        r.tick(cx);
    });
    h.update(|r, _| r.seek_pane(0, 0.1));
    assert!(h.read(|r| r.panes[0].ab).is_some(), "kept before A");
    h.update(|r, _| r.seek_pane(0, 0.9));
    assert_eq!(h.read(|r| r.panes[0].ab), None, "ended past B");
    h.update(|r, cx| r.toggle_ab(0, cx));
    h.update(|r, _| r.seek_pane_by(0, dur));
    assert_eq!(h.read(|r| r.panes[0].ab), h.read(whole), "the end is not past a B at the end");
    h.update(|r, cx| r.toggle_ab(0, cx));
    // A loop on, then another item: none.
    h.update(|r, cx| r.toggle_ab(0, cx));
    h.update(|r, cx| r.load_current(0, cx));
    assert_eq!(h.read(|r| r.panes[0].ab), None);
}

#[gpui::test]
fn b_dropped_before_the_playhead_takes_it_back_into_the_loop(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clips = clips.canonicalize().unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), clips.join("a.webm"))
        .unwrap();
    h.update(|r, cx| r.folders_picked(Vec::new(), cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(clips.clone()), cx));
    h.keys("enter");
    let dur = h.wait_for(|r| Some(r.panes[0].video.as_ref()?.status().1).filter(|&d| d > 0.0)).unwrap();
    h.update(|r, cx| r.toggle_ab(0, cx));
    // Paused at 80%, B dragged to half: mpv loops only when playback
    // crosses B, so from past it the video would play on to its end.
    let late = dur * 0.8;
    h.wait_for(|r| {
        let v = r.panes[0].video.as_ref()?;
        v.set_paused(true);
        v.seek_to(late);
        ((v.status().0 - late).abs() < 0.05).then_some(())
    })
    .unwrap();
    h.update(|r, cx| {
        r.drag_ab(0, true, 0.5, cx);
        r.ab_dropped(0, cx);
    });
    let (a, b) = h.read(|r| r.panes[0].ab).unwrap();
    h.wait_for(|r| {
        let t = r.panes[0].video.as_ref()?.status().0;
        (t >= a - 0.05 && t <= b + 0.05).then_some(())
    })
    .unwrap_or_else(|| panic!("the playhead stays past B ({a}..{b})"));
}

/// A video that ends while its seek bar is held lets go of it: the next
/// one took over the drag, and a menu no longer closed when the pointer
/// moved away. The bar is no longer drawn, so the button let go is never
/// heard there.
#[gpui::test]
fn a_video_ending_under_a_held_seek_bar_lets_go_of_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let generation = h.read(|r| r.panes[0].generation);
    h.update(|r, cx| {
        r.slider_held = Some("seek-0".into());
        r.on_video(0, generation, crate::video::Msg::Ended, cx);
    });
    assert_eq!(h.read(|r| r.slider_held.clone()), None);
}

#[gpui::test]
fn video_plays_seeks_and_moves_on(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clips = clips.canonicalize().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm");
    for n in ["a.webm", "b.webm"] {
        std::fs::copy(&fixture, clips.join(n)).unwrap();
    }
    // Rescan picks up the clips; their tiles get a frame as thumbnail.
    h.update(|r, cx| r.folders_picked(Vec::new(), cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(clips.clone()), cx));
    assert_eq!(h.read(|r| r.shown.len()), 2);
    for _ in 0..200 {
        h.settle();
        if h.read(|r| r.shown.iter().all(|&i| r.thumbs.get(i).is_some())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.read(|r| r.shown.iter().all(|&i| r.thumbs.get(i).is_some())));
    // Paused at once: the clip lasts a second, and played to its end it
    // moves on to the next by itself, which Page Down below then undid
    // (under coverage on CI it ended before the key came).
    h.cx.simulate_keystrokes("enter");
    h.update(|r, _| r.panes[0].play_pause());
    assert!(h.read(|r| r.panes[0].video.is_some() && r.panes[0].paused));
    // The shortcut sheet adds a video's keys.
    let titles = h.read(|r| r.help_groups().into_iter().map(|(t, _)| t).collect::<Vec<_>>());
    assert_eq!(titles, vec![Some("help.player"), Some("help.video")]);
    // No key listed twice with two meanings (Page Up/Down are chapters,
    // Up/Down the volume): the picture-only rows are left out.
    let labels: Vec<(Vec<&str>, &str)> =
        h.read(|r| r.help_groups().into_iter().flat_map(|(_, rows)| rows).map(|(k, l)| (k.to_vec(), l)).collect());
    for keys in [vec!["PgUp", "PgDn"], vec!["↑", "↓"]] {
        let meanings: Vec<&str> = labels.iter().filter(|(k, _)| *k == keys).map(|(_, l)| *l).collect();
        assert_eq!(meanings.len(), 1, "{keys:?}: {meanings:?}");
    }
    let meaning = |keys: &[&str]| labels.iter().find(|(k, _)| k == keys).map(|(_, l)| *l);
    assert_eq!(meaning(&["PgUp", "PgDn"]), Some("help.chapter"));
    assert_eq!(meaning(&["↑", "↓"]), Some("help.volume"));
    assert!(!labels.iter().any(|(_, l)| matches!(*l, "help.firstlast" | "help.zoom" | "help.zoomreset")));
    // Before mpv has read the clip, whether it has chapters is not known:
    // Page Down neither skips its chapters nor leaves it.
    let clip_a = h.read(|r| r.panes[0].current());
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.panes[0].current()), clip_a);
    // The duration comes from mpv once it has read the clip, on a tick.
    let read = |h: &mut Harness| {
        assert!(h.wait_frame(0));
        for _ in 0..200 {
            h.update(|r, cx| r.tick(cx));
            if h.read(|r| r.panes[0].time.1 > 0.0) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    assert!(read(&mut h), "duration is read from mpv");
    // Read, and without chapters: the next and previous file.
    h.keys("pagedown");
    assert_ne!(h.read(|r| r.panes[0].current()), clip_a);
    assert!(read(&mut h));
    h.keys("pageup");
    assert_eq!(h.read(|r| r.panes[0].current()), clip_a);
    assert!(read(&mut h));
    h.cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::none());
    h.keys("] [ space space up");
    h.update(|r, _| r.seek_pane(0, 0.5));
    // Speed: faster, back to normal, slower; it stays for the next clip.
    h.keys("> > backspace <");
    assert_eq!(h.read(|r| r.panes[0].speed), 0.75);
    // Frame steps pause on the frame.
    h.keys(". . ,");
    assert!(h.read(|r| r.panes[0].paused));
    h.keys("backspace space");
    assert!(h.read(|r| !r.panes[0].paused && r.panes[0].speed == 1.0));
    // In a slideshow the clip plays once, then the next one starts.
    h.keys("s");
    let first = h.read(|r| r.panes[0].current());
    // Up to 30 s, as `wait_for` waits: under coverage on a 4-core runner,
    // 300 rounds of 20 ms can run out before the clip does.
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        h.settle();
        // The app ticks on a timer the test clock does not run. A late
        // frame step that paused mpv is undone on the tick.
        h.update(|r, cx| r.tick(cx));
        if h.read(|r| r.panes[0].current()) != first {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_ne!(h.read(|r| r.panes[0].current()), first);
}

/// The database gives the numbers of a removed folder's files out again, so
/// a mark still kept by number would go to the next picture that comes in.
#[gpui::test]
fn marks_of_a_removed_folder_do_not_go_to_a_new_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let n = h.read(|r| r.lib.entries.len());
    let other = h._dir.0.join("Other");
    for i in 0..4 {
        picture(&other.join(format!("other_{i}.png")), 30, 30, i);
    }
    h.update(|r, cx| r.folders_picked(vec![other], cx));
    assert!(h.wait_for(|r| (r.lib.entries.len() == n + 4 && !r.indexing).then_some(())).is_some());
    h.update(|r, cx| {
        let theirs = |r: &Rosier| (0..n + 4).filter(|&i| !r.lib.entries[i].path.starts_with(&src)).collect::<Vec<_>>();
        for i in theirs(r) {
            r.toggle_favorite(i, cx);
            r.set_rating(i, 4, cx);
            r.toggle_hidden(i, cx);
        }
    });
    h.settle();
    // One of them is gone from the list before the folder is.
    std::fs::remove_file(h._dir.0.join("Other/other_3.png")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (r.lib.entries.len() == n + 3 && !r.indexing).then_some(())).is_some());
    let id = h.read(|r| r.lib.sources.iter().find(|s| s.path != src).unwrap().id);
    h.update(|r, cx| r.remove_source(id, cx));
    assert!(h.wait_for(|r| (r.lib.entries.len() == n && !r.indexing).then_some(())).is_some());
    for i in 0..4 {
        picture(&src.join(format!("trip/new_{i}.png")), 30, 30, 9);
    }
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (r.lib.entries.len() == n + 4 && !r.indexing).then_some(())).is_some());
    for i in 0..n + 4 {
        let marks = h.read(|r| (r.lib.is_favorite(i), r.lib.rating(i), r.lib.is_hidden(i)));
        assert_eq!(marks, (false, 0, false), "picture {i}, just come in, has marks");
    }
}

/// A folder that could not be taken out keeps what is not saved yet.
#[gpui::test]
fn a_folder_that_stays_keeps_its_unsaved_places(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (source, item) = h.read(|r| (r.lib.sources[0].id, r.lib.entries[0].id));
    let conn = crate::db::open(&h.read(|r| r.db_path.clone())).unwrap();
    conn.execute_batch("CREATE TRIGGER stay BEFORE DELETE ON source BEGIN SELECT RAISE(ABORT, 'locked'); END").unwrap();
    h.update(|r, cx| {
        r.watch_unsaved.insert(item, crate::db::Watch::default());
        r.remove_source(source, cx);
    });
    assert!(h.wait_for(|r| r.sync_note.as_ref().map(|_| ())).is_some(), "the failure is said");
    assert!(h.read(|r| r.watch_unsaved.contains_key(&item)));
}

/// At its start a book waits for the size of what it shows first, and for no
/// more. Further on, the pairs depend on the pages before.
#[gpui::test]
fn a_book_waits_only_for_the_sizes_it_shows_first(cx: &mut TestAppContext) {
    let dir = TempDir::new("first-sizes");
    let src = library(&dir.0);
    let (tall, wide) = (png(40, 60, 1), png(60, 40, 2));
    comic(&src.join("a.cbz"), [&tall, &tall, &tall, &wide, &tall, &tall].map(|p| p.clone()).into_iter());
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let i = h.wait_for(|r| r.lib.find(&r.lib.sources[0].path.join("a.cbz"))).unwrap();
    assert_eq!(h.read(|r| r.sizes_to_open(0, i)), 1, "the cover alone");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // The wide page is found out after the book shows, and stands alone.
    assert!(h.wait_for(|r| r.panes[0].wide.get(3).copied().unwrap_or(false).then_some(())).is_some());
    h.update(|r, cx| {
        r.go_to_page(0, 3, cx);
        let layout = crate::book::Layout { cover: false, ..r.panes[0].layout.unwrap() };
        r.set_layout(0, Some(layout), cx);
    });
    h.settle();
    assert_eq!(h.read(|r| (r.panes[0].page, r.sizes_to_open(0, i))), (3, usize::MAX));
    h.update(|r, _| r.panes[0].page = 0);
    h.update(|r, _| r.lib.watch.clear());
    assert_eq!(h.read(|r| r.sizes_to_open(0, i)), 2, "a pair first");
}

/// A pane whose last file went shows none: the place it had in the list
/// before is another file's by then.
#[gpui::test]
fn a_pane_emptied_by_a_rescan_shows_no_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let (shot, late) = h.read(|r| {
        (r.lib.find(&src.join("pngs/shot_0.png")).unwrap(), r.lib.find(&src.join("trip/day2/late.jpg")).unwrap())
    });
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, shot, cx);
        r.play_in_pane(1, late, cx);
    });
    assert!(h.wait_frame(1));
    std::fs::remove_dir_all(src.join("trip/day2")).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.panes[1].items.is_empty().then_some(())).is_some());
    assert_eq!(h.read(|r| r.panes[1].shown), None);
}

#[gpui::test]
fn new_files_appear_without_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // settle gives up after about a second; under coverage on CI the ten
    // thumbnails can take longer than that.
    let kept = h.wait_for(|r| {
        let n = (0..11).filter(|&i| r.thumbs.get(i).is_some()).count();
        (n == 10).then_some(n)
    });
    assert_eq!(kept, Some(10));
    picture(&h._dir.0.join("Pictures/trip/img_9.jpg"), 50, 50, 3);
    let seen = h.wait_for(|r| (r.lib.entries.len() == 12).then_some(()));
    assert!(seen.is_some(), "the new picture was not picked up");
    assert_eq!(h.read(|r| r.shown.len()), 12);
    // Thumbnails already made followed their files to the new order.
    let broken = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("broken.jpg")).unwrap());
    let shot = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("pngs/shot_1.png")).unwrap());
    assert!(h.read(|r| r.thumbs.failed(broken) && r.thumbs.get(shot).is_some()));
}

#[gpui::test]
fn the_next_picture_is_decoded_ahead(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("trip/img_0.jpg")).unwrap());
    h.update(|r, _| r.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    let next = h.read(|r| r.panes[0].items[r.panes[0].pos + 1]);
    for _ in 0..100 {
        h.settle();
        if h.read(|r| r.panes[0].is_ready(next)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(h.read(|r| r.panes[0].is_ready(next)));
    // Right shows it in the same frame, with no decode in between.
    h.cx.simulate_keystrokes("right");
    assert_eq!(h.read(|r| r.panes[0].shown), Some(next));
    // Left goes back to the kept picture just as fast.
    h.cx.simulate_keystrokes("left");
    assert_eq!(h.read(|r| r.panes[0].shown), Some(first));
}

/// A folder read as a book (two pages side by side) goes on that way into
/// the next folder: the pane keeps its book view as it steps across.
#[gpui::test]
fn book_view_carries_on_into_the_next_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first_png = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("pngs/shot_0.png")).unwrap());
    h.update(|r, _| r.select(first_png));
    h.keys("enter");
    assert!(h.wait_frame(0));
    let spread = crate::book::Layout { spread: true, rtl: false, vertical: false, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(spread), cx));
    // On past the folder's three pictures, into trip/.
    for _ in 0..4 {
        h.keys("right");
        assert!(h.wait_frame(0));
    }
    let folder =
        h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).and_then(|p| p.parent()).map(Path::to_path_buf));
    assert_ne!(
        folder,
        h.read(|r| r.lib.path(first_png).and_then(|p| p.parent()).map(Path::to_path_buf)),
        "now in another folder"
    );
    assert_eq!(h.read(|r| r.panes[0].layout), Some(spread), "still two pages side by side");
}

/// Two pages side by side in a folder pair only pictures: a book among
/// them stands alone, and turning the pages reaches it.
#[gpui::test]
fn two_pages_in_a_folder_leave_a_book_among_them_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/mixed");
    picture(&dir.join("a.jpg"), 40, 60, 1);
    let page = png(60, 90, 90);
    let book = dir.join("b.cbz");
    crate::book::tests::zip_of(&book, &[("01.png", &page), ("02.png", &page)]);
    picture(&dir.join("c.jpg"), 40, 60, 2);
    picture(&dir.join("d.jpg"), 40, 60, 3);
    let (a, book) = (dir.join("a.jpg").canonicalize().unwrap(), book.canonicalize().unwrap());
    h.update(|r, cx| r.rescan(cx));
    let a = h.wait_for(|r| r.lib.find(&a)).unwrap();
    let book = h.wait_for(|r| r.lib.find(&book)).unwrap();
    // Opened outside the library: the pane goes through the folder alone.
    h.update(|r, _| r.screen = Screen::Split);
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_frame(0));
    let two = crate::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(two), cx));
    assert_eq!(h.read(|r| r.book_view(0).map(|v| v.0.len())), Some(1), "the picture before the book alone");
    assert_eq!(h.read(|r| r.counter(0)), "1 / 4");
    h.keys("right");
    assert_eq!(h.read(|r| r.panes[0].current()), Some(book), "the book is not skipped");
    let c = h.read(|r| r.panes[0].items[2]);
    h.update(|r, cx| r.play_in_pane(0, c, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.counter(0)), "3-4 / 4", "the two pictures after it side by side");
}

/// From the library's All view, the next picture after a folder's last is
/// the first of the next folder, as the tiles go.
#[gpui::test]
fn the_next_picture_can_be_in_the_next_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let last_png = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("pngs/shot_2.png")).unwrap());
    let after = h.read(|r| r.shown[r.shown.iter().position(|&i| i == last_png).unwrap() + 1]);
    assert_ne!(
        h.read(|r| r.lib.path(after).and_then(|p| p.parent()).map(Path::to_path_buf)),
        h.read(|r| r.lib.path(last_png).and_then(|p| p.parent()).map(Path::to_path_buf)),
        "the tile after is in another folder"
    );
    h.update(|r, _| r.select(last_png));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("right");
    assert_eq!(h.read(|r| r.panes[0].current()), Some(after));
    h.keys("left");
    assert_eq!(h.read(|r| r.panes[0].current()), Some(last_png));
}

#[gpui::test]
fn zero_toggles_fit_and_actual_size(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].full), (32, 32));
    h.keys("0");
    // A 32 px picture at actual size is far smaller than the pane.
    assert!(h.read(|r| r.panes[0].zoom) < 1.0);
    h.keys("0");
    assert_eq!(h.read(|r| r.panes[0].zoom), 1.0);
}

#[gpui::test]
fn sorting_by_date_taken_reads_the_photos_dates(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // Copied photos: the file times say nothing, the Exif dates do.
    let dir = h._dir.0.join("Pictures/copied");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, stamp) in [
        ("a_last.jpg", "2024:05:01 09:00:00"),
        ("b_first.jpg", "2019:01:01 08:00:00"),
        ("c_middle.jpg", "2021:07:15 18:30:00"),
    ] {
        std::fs::write(dir.join(name), crate::camera::tests::jpeg_taken_at(stamp)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let read = h.wait_for(|r| {
        let ids: Vec<i64> = ["a_last.jpg", "b_first.jpg", "c_middle.jpg"]
            .iter()
            .filter_map(|n| r.lib.find(&dir.join(n)).map(|i| r.lib.entries[i].id))
            .collect();
        (ids.len() == 3 && ids.iter().all(|id| r.lib.taken.get(id).is_some_and(|&t| t > 0))).then_some(())
    });
    assert!(read.is_some(), "the dates are read in the background");
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(dir.clone()), cx);
        r.sort = SortBy::Taken;
        r.recompute_shown();
    });
    let names: Vec<String> = h.read(|r| r.shown.clone()).into_iter().map(|i| h.name(Some(i))).collect();
    assert_eq!(names, vec!["a_last.jpg", "c_middle.jpg", "b_first.jpg"], "newest taken first");
}

/// The status bar's layout buttons switch the grid to pictures kept in
/// shape: their sizes are read in the background only then, rows fill the
/// width, and the choice and the sizes stay for the next start.
#[gpui::test]
fn justified_rows_keep_each_pictures_shape(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/shapes");
    std::fs::create_dir_all(&dir).unwrap();
    // A wide and a tall PNG, read from their headers; a wide TIFF, whose
    // shape comes from its thumbnail instead.
    for (name, w, ht) in [("a_wide.png", 300, 100), ("b_tall.png", 100, 300), ("c_wide.tif", 240, 120)] {
        image::RgbImage::from_pixel(w, ht, image::Rgb([90, 140, 200])).save(dir.join(name)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let ix = |r: &Rosier, n: &str| r.lib.find(&dir.join(n));
    assert!(h.wait_for(|r| ix(r, "c_wide.tif")).is_some());
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    // Square tiles: no sizes read, every tile as wide as the next.
    assert!(h.read(|r| r.lib.shapes.is_empty()), "the square grid reads no sizes");
    let widths = |h: &mut Harness| {
        h.read(|r| ["a_wide.png", "b_tall.png", "c_wide.tif"].map(|n| r.rows.span(ix(r, n).unwrap()).1))
    };
    let [a, b, c] = widths(&mut h);
    assert!(a == b && b == c, "square: {a} {b} {c}");
    // Justified: the 3:1 PNG nine times as wide as the 1:3 one, the 2:1
    // TIFF six times once its thumbnail is made (less the gaps).
    h.update(|r, cx| r.toggle_justified(cx));
    assert!(h.read(|r| r.justified));
    let shaped = h.wait_for(|r| {
        let w = ["a_wide.png", "b_tall.png", "c_wide.tif"].map(|n| r.rows.span(ix(r, n).unwrap()).1);
        (w[0] > 2.0 * w[1] && w[2] > 1.5 * w[1]).then_some(w)
    });
    assert!(shaped.is_some(), "tiles follow the pictures: {:?}", widths(&mut h));
    let id = h.read(|r| r.lib.entries[ix(r, "a_wide.png").unwrap()].id);
    assert_eq!(h.read(|r| r.lib.shapes.get(&id).copied()), Some((300, 100)));
    // Kept for the next start: the layout and the sizes read.
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.lib.find(&dir.join("a_wide.png"))).is_some());
    assert!(h.read(|r| r.justified));
    assert_eq!(h.read(|r| r.lib.shapes.get(&id).copied()), Some((300, 100)));
    // Square again from the other button.
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    h.update(|r, cx| r.toggle_justified(cx));
    assert!(!h.read(|r| r.justified));
    let [a, b, _] = widths(&mut h);
    assert_eq!(a, b);
}

#[gpui::test]
fn synced_panes_zoom_and_pan_together(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let (a, b) = h
        .read(|r| (r.lib.find(&src.join("trip/img_1.jpg")).unwrap(), r.lib.find(&src.join("trip/img_2.jpg")).unwrap()));
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, b, cx);
    });
    assert!(h.wait_frame(0) && h.wait_frame(1));
    // Apart: zooming one pane leaves the other.
    h.update(|r, cx| r.zoom_pane(0, 2.0, (30.0, 10.0), cx));
    assert_eq!(h.read(|r| r.panes[1].zoom), 1.0);
    // Y: the other pane takes the view at once, and follows from then on.
    h.keys("y");
    assert!(h.read(|r| r.sync_view));
    let view = |h: &mut Harness, ix: usize| h.read(|r| (r.panes[ix].zoom, r.panes[ix].pan));
    assert_eq!(view(&mut h, 1), view(&mut h, 0));
    h.update(|r, cx| r.zoom_pane(1, 1.5, (-50.0, 0.0), cx));
    assert_eq!(view(&mut h, 0), view(&mut h, 1));
    assert!(view(&mut h, 0).0 > 2.9);
    // Stepping one pane on keeps the view: its next picture takes the other's.
    let before = view(&mut h, 0);
    h.keys("right");
    let next = h.read(|r| r.panes[1].generation);
    assert!(h.wait_for(|r| (r.panes[1].shown_gen == next).then_some(())).is_some());
    assert_eq!(view(&mut h, 1), before, "the stepped pane");
    assert_eq!(view(&mut h, 0), before, "the other pane");
    h.keys("0");
    assert_eq!(view(&mut h, 0), (1.0, (0.0, 0.0)), "0 fits both");
    assert_eq!(view(&mut h, 1), (1.0, (0.0, 0.0)));
    // Y again: apart once more.
    h.keys("y");
    h.update(|r, cx| r.zoom_pane(0, 2.0, (0.0, 0.0), cx));
    assert_eq!(h.read(|r| r.panes[1].zoom), 1.0);
}

/// In a folder's vertical column, the info panel follows the picture at the
/// top as it scrolls.
#[gpui::test]
fn the_info_panel_follows_a_scrolled_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/shots");
    std::fs::create_dir_all(&dir).unwrap();
    for (k, day) in ["01", "02", "03"].iter().enumerate() {
        let jpeg = crate::camera::tests::jpeg_taken_at(&format!("2016:02:{day} 10:33:36"));
        std::fs::write(dir.join(format!("{k}.jpg")), jpeg).unwrap();
    }
    let first = dir.join("0.jpg").canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&first)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = crate::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    assert!(h.read(|r| r.strip_at(0)).is_some());
    h.update(|r, cx| r.toggle_info(cx));
    assert!(h.wait_for(|r| r.panes[0].info.as_ref().filter(|(at, _)| *at == i).map(|_| ())).is_some());
    // Down past the first picture: the next one's details.
    let ph = h.read(|r| r.panes[0].rect.3);
    h.update(|r, cx| r.scroll_strip(0, ph * 3.0, cx));
    let top = h.read(|r| r.panes[0].current()).unwrap();
    assert_ne!(top, i);
    assert!(h.wait_for(|r| r.panes[0].info.as_ref().filter(|(at, _)| *at == top).map(|_| ())).is_some());
}

/// A picture whose date taken is changed by another program is read again on
/// the next scan, so sorting by date taken follows it.
#[gpui::test]
fn a_date_taken_changed_elsewhere_is_read_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/camera");
    std::fs::create_dir_all(&dir).unwrap();
    let shot = dir.join("shot.jpg");
    std::fs::write(&shot, crate::camera::tests::jpeg_taken_at("2016:02:03 10:33:36")).unwrap();
    // Another picture between the old date and the new one.
    std::fs::write(dir.join("mid.jpg"), crate::camera::tests::jpeg_taken_at("2018:05:05 05:05:05")).unwrap();
    let path = shot.canonicalize().unwrap();
    let mid = dir.join("mid.jpg").canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    let m = h.wait_for(|r| r.lib.find(&mid)).unwrap();
    let (id, mid_id) = h.read(|r| (r.lib.entries[i].id, r.lib.entries[m].id));
    let first = h.wait_for(|r| r.lib.taken.get(&id).copied()).unwrap();
    assert!(h.wait_for(|r| r.lib.taken.get(&mid_id).copied()).is_some());
    h.update(|r, _| {
        r.sort = crate::library::SortBy::Taken;
        r.recompute_shown();
    });
    let order = |r: &Rosier, a: &std::path::Path, b: &std::path::Path| {
        let at = |p: &std::path::Path| r.shown.iter().position(|&k| r.lib.entries[k].path == p);
        at(a) < at(b)
    };
    let before = h.read(|r| order(r, &path, &mid));
    // Another program sets another date (and the file's size changes).
    let mut edited = crate::camera::tests::jpeg_taken_at("2020:07:08 09:10:11");
    edited.extend_from_slice(&[0u8; 16]);
    std::fs::write(&shot, edited).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let second = h.wait_for(|r| r.lib.taken.get(&id).copied().filter(|&t| t != first)).unwrap();
    assert!(second > first, "{first} -> {second}");
    // Sorted by date taken, the two pictures trade places.
    assert!(h.wait_for(|r| (order(r, &path, &mid) != before).then_some(())).is_some());
}

#[gpui::test]
fn the_info_panel_reads_what_the_camera_recorded(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/camera");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shot.jpg"), crate::camera::tests::jpeg_taken_at("2016:02:03 10:33:36")).unwrap();
    let path = dir.join("shot.jpg").canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.panes[0].info.is_none()), "read only once the panel is open");
    h.keys("i");
    let taken = h.wait_for(|r| r.panes[0].info.as_ref().and_then(|(at, inf)| (*at == i).then(|| inf.taken.clone())));
    assert_eq!(taken.flatten().as_deref(), Some("2016-02-03 10:33"));
    h.keys("i");
    assert!(!h.read(|r| r.show_info));
}

/// O marks the clipped parts of the picture, and the info panel shows its
/// histogram: a picture whose left half is white and right half gray has
/// half of it clipped, and only that half carries the red overlay.
#[gpui::test]
fn clipping_shows_over_the_picture_and_in_the_histogram(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/tones");
    std::fs::create_dir_all(&dir).unwrap();
    let img = image::RgbImage::from_fn(64, 32, |x, _| {
        if x < 32 { image::Rgb([255, 255, 255]) } else { image::Rgb([128, 128, 128]) }
    });
    img.save(dir.join("half.png")).unwrap();
    let path = dir.join("half.png").canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.panes[0].tones.is_none()), "worked out only when asked for");
    h.keys("i");
    let share = h.wait_for(|r| r.panes[0].tones.as_ref().and_then(|t| t.histogram.as_ref()).map(|h| h.highlights));
    assert!(share.is_some_and(|s| (s - 0.5).abs() < 0.05), "{share:?}");
    h.keys("o");
    let mask = h.wait_for(|r| r.panes[0].tones.as_ref().and_then(|t| t.mask.clone())).unwrap();
    let bytes = mask.as_bytes(0).unwrap();
    let w = i32::from(mask.size(0).width) as usize;
    let at = |x: usize| &bytes[x * 4..x * 4 + 4];
    assert_eq!(at(1)[3], 255, "the white half is marked");
    assert_eq!(at(w - 2)[3], 0, "the gray half is not");
    assert!(h.read(|r| r.pane_layers(0, 800.0, 600.0).0.iter().any(|l| l.shows(&mask))), "drawn over the picture");
    h.keys("o");
    assert!(!h.read(|r| r.pane_layers(0, 800.0, 600.0).0.iter().any(|l| l.shows(&mask))), "and taken away");
    assert!(h.read(|r| r.panes[0].tones.as_ref().is_some_and(|t| t.mask.is_none())), "and let go of");
    // On and off again before the overlay is made: it is not kept.
    h.update(|r, _| r.panes[0].tones = None);
    h.update(|r, cx| {
        r.toggle_clipping(cx);
        r.refresh_tones(cx);
        r.toggle_clipping(cx);
    });
    assert!(h.wait_for(|r| r.panes[0].tones.as_ref().filter(|t| !t.busy).map(|_| ())).is_some());
    assert!(h.read(|r| r.panes[0].tones.as_ref().is_some_and(|t| t.mask.is_none() && !t.masked)), "made off: dropped");
}

#[gpui::test]
fn every_pane_keeps_its_sound_until_muted(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let a = h.read(|r| r.lib.find(&src.join("trip/img_1.jpg")).unwrap());
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, a, cx);
    });
    // Moving focus does not silence the other pane.
    h.keys("tab");
    assert_eq!(h.read(|r| (r.panes[0].muted, r.panes[1].muted)), (false, false));
    // M mutes the focused pane only, and again lets it be heard.
    let f = h.read(|r| r.focused);
    h.keys("m");
    assert!(h.read(|r| r.panes[f].muted && !r.panes[1 - f].muted));
    h.keys("m");
    assert!(!h.read(|r| r.panes[f].muted));
}

#[gpui::test]
fn the_fit_menu_sets_how_the_picture_fills_the_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right right enter");
    assert!(h.wait_frame(0));
    let (w, hgt) = h.read(|r| (r.panes[0].rect.2, r.panes[0].rect.3));
    // Stretch: the picture covers the whole pane.
    h.update(|r, cx| r.set_fit(0, crate::pane::Fit::Stretch, cx));
    let p = h.read(|r| r.panes[0].placement());
    assert_eq!((p.2, p.3), (w, hgt));
    // Actual size: one picture pixel per screen pixel; 0 goes to the whole
    // picture and back.
    h.update(|r, cx| r.set_fit(0, crate::pane::Fit::Actual, cx));
    let (full, scale) = h.read(|r| (r.panes[0].full, r.panes[0].px_size.0 as f32 / r.panes[0].rect.2));
    let p = h.read(|r| r.panes[0].placement());
    assert!((p.2 * scale - full.0 as f32).abs() < 1.0, "{p:?} for {full:?}");
    h.keys("0");
    assert!(h.read(|r| r.panes[0].zoom) != 1.0);
    h.keys("0");
    assert_eq!(h.read(|r| r.panes[0].zoom), 1.0);
    // Kept for the next picture in that pane.
    h.keys("right");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].fit), crate::pane::Fit::Actual);
    // Over a picture, the player's keys and not a video's.
    let titles = h.read(|r| r.help_groups().into_iter().map(|(t, _)| t).collect::<Vec<_>>());
    assert_eq!(titles, vec![Some("help.player")]);
    // Over a picture, Up and Down leave the volume (a video's) alone.
    let volume = h.read(|r| r.panes[0].volume);
    h.keys("down down up down");
    assert_eq!(h.read(|r| r.panes[0].volume), volume);
    // Esc with the menu open closes the menu and stays in the viewer.
    h.update(|r, _| r.pane_menu = Some((0, PaneMenu::Fit)));
    h.keys("escape");
    assert_eq!(h.read(|r| (r.pane_menu, r.screen)), (None, Screen::Split));
    // The layout menu too.
    h.update(|r, _| r.layout_open = true);
    h.keys("escape");
    assert_eq!(h.read(|r| (r.layout_open, r.screen)), (false, Screen::Split));
    // A speed menu left set from a video that ended (a picture shows now) is
    // not open: the keys still work.
    h.update(|r, _| r.pane_menu = Some((0, PaneMenu::Speed)));
    let before = h.read(|r| r.panes[0].current());
    h.keys("right");
    assert_ne!(h.read(|r| r.panes[0].current()), before);
}

#[gpui::test]
fn the_last_session_comes_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let img = h.read(|r| r.lib.find(&src.join("trip/img_3.jpg")).unwrap());
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(src.join("pngs")), cx);
        r.sort = SortBy::Size;
        r.tile_size = 240.0;
    });
    h.keys("2");
    h.update(|r, cx| r.play_in_pane(1, img, cx));
    h.keys("r r > >");
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.screen), Screen::Split, "back in the player");
    assert_eq!(h.read(|r| (r.split(), r.focused, r.sort, r.tile_size)), (2, 1, SortBy::Size, 240.0));
    assert_eq!(h.read(|r| r.scope.clone()), Scope::Folder(src.join("pngs")));
    assert_eq!(h.read(|r| r.panes[0].source.clone()), None);
    assert!(h.wait_frame(1));
    let cur = h.read(|r| r.panes[1].current());
    assert_eq!(h.name(cur), "img_3.jpg");
    assert_eq!(h.read(|r| (r.panes[1].shuffle, r.panes[1].speed)), (true, 1.5));
    assert!(h.read(|r| r.panes[1].paused), "nothing starts playing by itself");
    // Back in the library, then the player again: nothing is lost.
    h.keys("escape escape");
    assert_eq!(h.read(|r| r.screen), Screen::Split);
}

#[gpui::test]
fn a_pane_opened_from_the_library_keeps_its_list_after_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let img = h.read(|r| r.lib.find(&src.join("trip/img_3.jpg")).unwrap());
    // Every folder, largest first: the pane goes through that list, not
    // through img_3's folder in name order.
    h.update(|r, cx| {
        r.sort = SortBy::Size;
        r.recompute_shown();
        r.open(img, cx);
    });
    let before = h.read(|r| (r.panes[0].items.clone(), r.panes[0].pos));
    assert_eq!(before.0, h.read(|r| r.shown.clone()));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| (r.panes[0].items.clone(), r.panes[0].pos)), before);
    assert!(h.read(|r| r.panes[0].listed), "a change to the library keeps the list too");
}

/// Back in the library, the selection is on the file the viewer showed
/// last, not on the one that was opened.
#[gpui::test]
fn the_library_selects_the_file_the_viewer_showed_last(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    let opened = h.read(|r| r.selected);
    h.keys("right");
    h.keys("right");
    h.settle();
    let now = h.read(|r| r.panes[0].current());
    assert_ne!(now, opened);
    h.keys("escape");
    h.settle();
    assert_eq!(h.read(|r| (r.screen, r.selected)), (Screen::Browse, now));
}

#[gpui::test]
fn dropped_files_and_folders_open(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    // A folder already in the library is shown in the grid.
    h.update(|r, cx| r.dropped(&[src.join("trip")], None, cx));
    assert_eq!(h.read(|r| (r.screen, r.shown.len())), (Screen::Browse, 7));
    // A picture in the library plays at once, in the pane it was dropped on.
    h.keys("2");
    h.update(|r, cx| r.dropped(&[src.join("pngs/shot_2.png")], Some(1), cx));
    assert!(h.wait_frame(1));
    let cur = h.read(|r| r.panes[1].current());
    assert_eq!(h.name(cur), "shot_2.png");
    // A picture from elsewhere plays with its folder, which stays out of
    // the library.
    let elsewhere = h._dir.0.join("Downloads/new.png");
    picture(&elsewhere, 20, 20, 1);
    std::fs::write(h._dir.0.join("Downloads/notes.txt"), b"x").unwrap();
    h.update(|r, cx| r.dropped(std::slice::from_ref(&elsewhere), None, cx));
    let mut played = false;
    for _ in 0..200 {
        h.settle();
        let cur = h.read(|r| r.panes[r.focused].current());
        if h.name(cur) == "new.png" {
            played = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(played, "the dropped picture did not play");
    assert_eq!(h.read(|r| r.lib.sources.len()), 1);
    // Anything else is ignored.
    let before = h.read(|r| r.lib.sources.len());
    let others = [PathBuf::from("/no/such/file.jpg"), h._dir.0.join("Downloads/notes.txt")];
    h.update(|r, cx| r.dropped(&others, None, cx));
    assert_eq!(h.read(|r| r.lib.sources.len()), before);
}

#[gpui::test]
fn regression_folder_of_a_picture_dropped_in_private_mode_is_forgotten(cx: &mut TestAppContext) {
    // Private mode keeps no history, but a picture dropped from outside the
    // library put its folder in the library for good: the next start
    // listed it, with everything else in it.
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.toggle_private(cx));
    let elsewhere = h._dir.0.join("Downloads/new.png");
    picture(&elsewhere, 20, 20, 1);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&elsewhere), None, cx));
    let played = h.wait_for(|r| {
        let cur = r.panes[r.focused].current();
        cur.and_then(|i| r.lib.path(i)).filter(|p| p.ends_with("new.png")).map(|_| ())
    });
    assert!(played.is_some(), "the dropped picture plays");
    assert_eq!(h.read(|r| r.lib.sources.len()), 1, "its folder stays out of the library");
    let mut h = h.restart(cx);
    h.settle();
    assert_eq!(h.read(|r| r.lib.sources.len()), 1, "and out after a restart");
}

/// A folder dropped in private mode, then removed and added again outside
/// it, is the library's for good, and quitting does not take it away.
#[gpui::test]
fn a_private_drop_added_again_in_public_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 20, 20, 1);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.dropped(std::slice::from_ref(&folder), None, cx));
    assert!(h.wait_for(|r| (r.lib.sources.len() == 2 && !r.indexing).then_some(())).is_some());
    h.update(|r, cx| r.toggle_private(cx));
    let id = h.read(|r| r.lib.sources.iter().find(|s| s.path.ends_with("Elsewhere")).unwrap().id);
    h.update(|r, cx| r.remove_source(id, cx));
    assert!(h.wait_for(|r| (r.lib.sources.len() == 1 && !r.indexing).then_some(())).is_some());
    h.update(|r, cx| r.dropped(std::slice::from_ref(&folder), None, cx));
    assert!(h.wait_for(|r| (r.lib.sources.len() == 2 && !r.indexing).then_some(())).is_some());
    let mut h = h.restart(cx);
    h.settle();
    assert_eq!(h.read(|r| r.lib.sources.len()), 2, "the folder added in public stays");
}

/// A folder dropped in private mode holds a library folder. It is
/// shown, but the library does not grow to it, now or after a restart.
#[gpui::test]
fn a_private_drop_of_a_folder_above_the_library_adds_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let parent = h._dir.0.clone();
    picture(&parent.join("Work/w.png"), 20, 20, 1);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.dropped(std::slice::from_ref(&parent), None, cx));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    let sources = h.read(|r| r.lib.sources.iter().map(|s| s.path.clone()).collect::<Vec<_>>());
    assert_eq!(sources.len(), 1);
    assert!(sources[0].ends_with("Pictures"), "the library keeps its own folder: {sources:?}");
    let mut h = h.restart(cx);
    h.settle();
    assert!(h.read(|r| r.lib.sources[0].path.ends_with("Pictures")));
    assert!(h.read(|r| r.lib.find(&parent.join("Work/w.png").canonicalize().unwrap()).is_none()));
}

/// An animation decoded smaller than it is (one past the frame budget),
/// zoomed in, gets no still cut-out of its first frame over it.
#[gpui::test]
fn a_zoomed_animation_gets_no_still_cut_out(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/anim/big.gif");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, crate::anim::tests::gif(4, 40, 20, 8)).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path.canonicalize().unwrap())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let frames = h.wait_for(|r| r.panes[0].frame.as_ref().map(|f| f.frame_count()).filter(|n| *n > 1));
    assert_eq!(frames, Some(4));
    h.update(|r, _| {
        let p = &mut r.panes[0];
        // As decoded at a quarter of its size, and zoomed in.
        p.full = (160, 80);
        p.zoom = 3.0;
    });
    assert!(h.read(|r| !r.panes[0].wants_detail()), "the animation plays on, uncovered");
}

#[gpui::test]
fn animated_gifs_play_in_the_player(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/anim/loop.gif");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, crate::anim::tests::gif(4, 40, 20, 8)).unwrap();
    h.update(|r, cx| r.rescan(cx));
    // The library keeps canonical paths (/private/var on macOS), and the
    // rescan runs in the background.
    let path = path.canonicalize().unwrap();
    let found = h.wait_for(|r| r.lib.find(&path));
    let i = found.expect("the rescan finds the GIF");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // The first frame shows at once; every frame follows.
    let frames = h.wait_for(|r| r.panes[0].frame.as_ref().map(|f| f.frame_count()).filter(|n| *n > 1));
    assert_eq!(frames, Some(4));
    assert!(h.read(|r| !r.panes[0].partial));
    assert_eq!(h.read(|r| r.panes[0].full), (40, 20));
}

#[gpui::test]
fn the_sponsor_dialog_explains_then_opens_github_sponsors(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        r.show_sponsor = true;
        cx.notify();
    });
    h.settle();
    h.keys("escape");
    assert!(h.read(|r| !r.show_sponsor), "Esc closes it");
    assert_eq!(h.cx.opened_url(), None, "nothing opens until asked");
    h.update(|r, _| r.show_sponsor = true);
    h.update(|r, cx| r.open_sponsor_page(cx));
    assert_eq!(h.cx.opened_url().as_deref(), Some(crate::ui_sponsor::SPONSOR_URL));
    assert!(h.read(|r| !r.show_sponsor));
}

/// The lengths of many videos are read several at a time, saved in
/// batches, and still known after a restart without reading them again.
#[gpui::test]
fn video_lengths_are_read_together_and_kept(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let films = films.canonicalize().unwrap();
    let movies: Vec<PathBuf> = (0..7).map(|k| films.join(format!("clip_{k}.mkv"))).collect();
    for m in &movies {
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tracks.mkv"), m).unwrap();
    }
    h.update(|r, cx| r.rescan(cx));
    let all = |r: &Rosier| movies.iter().all(|m| r.lib.find(m).is_some_and(|i| r.lib.duration(i).is_some()));
    assert!(h.wait_for(|r| all(r).then_some(())).is_some(), "every length is read");
    assert!(h.wait_for(|r| (!r.probing).then_some(())).is_some());
    let mut h = h.restart(cx);
    assert!(h.read(|r| r.lib.without_duration().is_empty()), "kept in the database");
    assert!(h.read(all));
}

/// A video copied over by another of the same name keeps neither the old
/// one's length nor where the user stopped in it, nor its watch profile.
#[gpui::test]
fn a_replaced_video_forgets_the_old_ones_length_and_place(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let clip = root.join("clip.webm");
    let screens = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens");
    std::fs::copy(screens.join("replaced/long.webm"), &clip).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&clip)).expect("found");
    let id = h.read(|r| r.lib.entries[i].id);
    h.update(|r, _| {
        r.lib.watch.insert(id, crate::db::Watch { duration: Some(60.0), position: 30.0, at: 1, ..Default::default() });
        r.lib.heat.insert(id, vec![1.0; 100]);
        r.heat_unsaved.insert(id);
        r.watch_unsaved.insert(id, r.lib.watch[&id]);
    });
    assert_eq!(h.read(|r| r.lib.resume_at(i)), Some(30.0));
    std::fs::copy(screens.join("library/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let gone = |r: &Rosier| r.lib.watch.get(&id).is_none_or(|w| w.position == 0.0 && w.duration != Some(60.0));
    assert!(h.wait_for(|r| gone(r).then_some(())).is_some(), "the old length and place are gone");
    let i = h.read(|r| r.lib.find(&clip).unwrap());
    assert_eq!(h.read(|r| r.lib.resume_at(i)), None, "it starts from the beginning");
    assert!(h.read(|r| !r.lib.heat.contains_key(&id)), "its watch profile too");
    assert!(
        h.read(|r| !r.watch_unsaved.contains_key(&id) && !r.heat_unsaved.contains(&id)),
        "and nothing old is saved"
    );
    assert!(h.read(|r| r.lib.continue_entries().is_empty()), "nothing to continue");
}

#[gpui::test]
fn regression_chapter_jump_inside_the_ab_loop_keeps_it(cx: &mut TestAppContext) {
    // Chapters at 0, 10 and 20 s, a loop to 15 s, paused at 9.75 s: Page
    // Down goes to the chapter at 10 s, inside the loop. rosier guessed
    // the chapter playing from the time plus half a second, took the jump
    // for one to 20 s, and turned the loop off.
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let movie = films.canonicalize().unwrap().join("movie.mkv");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&movie).filter(|&i| r.lib.duration(i).is_some())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    // Paused as the pane knows it too. rosier sets mpv from the pane again
    // (when the window is active again, say), so mpv alone would play on.
    h.update(|r, _| {
        r.panes[0].paused = true;
        r.panes[0].video.as_ref().unwrap().set_paused(true);
    });
    let duration = h.read(|r| r.panes[0].time.1);
    assert!((duration - 30.0).abs() < 1.0, "{duration}");
    h.update(|r, _| r.seek_pane(0, 9.75 / duration));
    // Wait on where mpv itself stands, paused. The pane's time says 9.75 as
    // soon as the seek is asked for, and on a slow runner mpv may land later.
    let mut pos = 0.0;
    for _ in 0..500 {
        h.update(|r, cx| r.tick(cx));
        pos = h.read(|r| r.panes[0].video.as_ref().unwrap().status().0);
        if (pos - 9.75).abs() < 0.1 && h.read(|r| r.panes[0].video.as_ref().unwrap().is_paused()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!((pos - 9.75).abs() < 0.1, "paused at {pos}");
    assert!(h.read(|r| r.panes[0].video.as_ref().unwrap().is_paused()), "mpv is paused");
    h.update(|r, _| {
        let p = &mut r.panes[0];
        p.ab = Some((0.0, 15.0));
        p.video.as_ref().unwrap().set_ab(p.ab);
    });
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.panes[0].ab), Some((0.0, 15.0)), "the loop stays");
}

#[gpui::test]
fn regression_a_length_read_from_a_file_since_replaced_is_not_kept(cx: &mut TestAppContext) {
    // A video copied over another: the watcher heard of the copy half
    // written, its length could not be read, and that answer came after
    // the rescan of the whole file had cleared the mark. The new file was
    // marked as unreadable and its length never shown (macOS E2E,
    // replaced). An answer for the file as it was is not kept.
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let mut was = r.lib.entries[0].clone();
        was.size += 1;
        let id = was.id;
        r.apply_probes(vec![(was.clone(), None)], cx);
        assert!(!r.probe_failed.contains(&id), "the file there now is read again");
        r.apply_probes(vec![(was, Some(12.0))], cx);
        assert_ne!(r.lib.duration(0), Some(12.0), "nor the old file's length kept for it");
        // An answer for the file as it is now is kept.
        let now = r.lib.entries[0].clone();
        r.apply_probes(vec![(now, Some(7.0))], cx);
        assert_eq!(r.lib.duration(0), Some(7.0));
    });
}

/// A video taken off Continue watching stays off while it sits paused in a
/// pane. Private mode and quitting note the places of open videos, which
/// put its old place back. Played on, it is back on the list.
#[gpui::test]
fn a_video_taken_off_continue_watching_stays_off_while_paused(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let movie = films.canonicalize().unwrap().join("movie.mkv");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&movie).filter(|&i| r.lib.duration(i).is_some())).expect("indexed");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // To 0:15, asked again until the player has the length and goes there.
    let at = |h: &mut Harness| h.read(|r| r.panes[0].video.as_ref().map_or(0.0, |v| v.status().0));
    for _ in 0..200 {
        h.update(|r, cx| r.tick(cx));
        if at(&mut h) > 12.0 {
            break;
        }
        h.update(|r, _| r.seek_pane(0, 0.5));
        std::thread::sleep(Duration::from_millis(20));
    }
    h.update(|r, _| r.note_video_places());
    let pos = at(&mut h);
    assert_eq!(h.read(|r| r.lib.continue_entries()), vec![i], "at {pos}");
    h.keys("space");

    h.update(|r, cx| r.drop_from_continue(i, cx));
    assert!(h.read(|r| r.lib.continue_entries().is_empty()));
    h.update(|r, cx| r.tick(cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, _| r.note_video_places());
    assert!(h.read(|r| r.lib.continue_entries().is_empty()), "the paused place is not noted again");

    let paused = at(&mut h);
    h.keys("space");
    for _ in 0..100 {
        h.update(|r, cx| r.tick(cx));
        if at(&mut h) > paused + 2.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    h.update(|r, _| r.note_video_places());
    assert_eq!(h.read(|r| r.lib.continue_entries()), vec![i], "played on, it is back");
}

/// A video seen to its end leaves Not finished. Its mark taken off while it
/// stands there, it stays off until the end is reached again. In private
/// mode nothing is marked.
#[gpui::test]
fn a_video_seen_to_its_end_is_finished_until_the_mark_is_taken_off(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let movie = films.canonicalize().unwrap().join("movie.mkv");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&movie).filter(|&i| r.lib.duration(i).is_some())).expect("indexed");
    h.update(|r, cx| r.set_scope(Scope::Unfinished, cx));
    assert_eq!(h.read(|r| r.shown.clone()), vec![i], "never opened, and no photo beside it");
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.keys("space");
    // Paused, to a part of its 30 seconds.
    let go = |h: &mut Harness, part: f64| {
        for _ in 0..200 {
            h.update(|r, _| r.seek_pane(0, part));
            std::thread::sleep(Duration::from_millis(20));
            h.update(|r, cx| r.tick(cx));
            if h.read(|r| (r.panes[0].time.0 - part * 30.0).abs() < 1.0) {
                return;
            }
        }
        panic!("never got to {part}");
    };
    go(&mut h, 0.98);
    assert!(!h.read(|r| r.lib.is_finished(i)), "private");
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    if !h.read(|r| r.panes[0].paused) {
        h.keys("space");
    }
    go(&mut h, 0.5);
    assert!(!h.read(|r| r.lib.is_finished(i)), "half way");
    let listed = h.read(|r| r.test_recomputed);
    h.update(|r, _| assert!(!r.save_watch() && r.watch_unsaved.is_empty()));
    assert_eq!(h.read(|r| r.test_recomputed), listed, "a place in it changes nothing in the list");
    go(&mut h, 0.98);
    assert!(h.read(|r| r.lib.is_finished(i)));
    h.update(|r, _| r.save_watch());
    assert!(h.read(|r| r.shown.is_empty()), "it left the list");

    h.update(|r, cx| r.unfinish(i, cx));
    assert_eq!(h.read(|r| r.shown.clone()), vec![i], "back at once");
    h.update(|r, cx| r.tick(cx));
    h.update(|r, _| r.note_video_places());
    assert!(!h.read(|r| r.lib.is_finished(i)), "it stands at its end still");
    go(&mut h, 0.5);
    go(&mut h, 0.98);
    assert!(h.read(|r| r.lib.is_finished(i)), "there again");
}

#[gpui::test]
fn videos_continue_where_they_stopped_and_switch_tracks(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let films = films.canonicalize().unwrap();
    let movie = films.join("movie.mkv");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.rescan(cx));
    // The length is read in the background, for the tile.
    let i = h.wait_for(|r| r.lib.find(&movie).filter(|&i| r.lib.duration(i).is_some()));
    let i = i.expect("the length of the video is read");
    assert!((h.read(|r| r.lib.duration(i)).unwrap() - 30.0).abs() < 1.0);
    assert_eq!(h.read(|r| r.lib.continue_entries().len()), 0);

    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    // Two audio tracks and subtitles: both can be picked.
    let tracks = h.read(|r| r.panes[0].tracks.clone());
    assert_eq!(tracks.iter().filter(|t| t.kind == TrackKind::Audio).count(), 2);
    // Without a sound device (CI) mpv plays no audio track at all.
    let sound = tracks.iter().any(|t| t.kind == TrackKind::Audio && t.selected);
    let sub = tracks.iter().find(|t| t.kind == TrackKind::Sub).expect("the subtitles are listed").id;
    let commentary = tracks.iter().find(|t| t.title.as_deref() == Some("Commentary")).unwrap().id;
    h.update(|r, cx| r.set_track(0, TrackKind::Audio, Some(commentary), cx));
    h.update(|r, cx| r.set_track(0, TrackKind::Sub, Some(sub), cx));
    let picked = h.read(|r| r.panes[0].tracks.iter().filter(|t| t.selected).map(|t| t.id).collect::<Vec<_>>());
    assert!(picked.contains(&sub), "{picked:?}");
    assert!(!sound || picked.contains(&commentary), "{picked:?}");
    h.update(|r, cx| r.set_track(0, TrackKind::Sub, None, cx));
    assert!(h.read(|r| !r.panes[0].tracks.iter().any(|t| t.kind == TrackKind::Sub && t.selected)));
    h.keys("c");
    assert!(h.read(|r| r.panes[0].tracks.iter().any(|t| t.kind == TrackKind::Sub && t.selected)), "C turns them on");
    // What a key did shows in a note.
    let note = |r: &Rosier| r.note_over(0).unwrap_or_default();
    let sub_name = h.read(|r| {
        r.panes[0].tracks.iter().find(|t| t.kind == TrackKind::Sub && t.selected).map(crate::ui_menus::track_label)
    });
    assert_eq!(h.read(note), format!("{}: {}", crate::i18n::t("tracks.subs"), sub_name.unwrap()));
    // Up and Down move a video's volume in steps of 5.
    let volume = h.read(|r| r.panes[0].volume);
    h.keys("up up down");
    assert_eq!(h.read(|r| r.panes[0].volume), (volume + 5.0).min(100.0));
    assert_eq!(h.read(note), crate::i18n::tf("note.volume", &[("n", format!("{:.0}", (volume + 5.0).min(100.0)))]));
    h.keys(">");
    assert_eq!(h.read(note), "1.25×");
    h.keys("backspace m");
    assert_eq!(h.read(note), crate::i18n::t("note.muted"));
    h.keys("m");

    // Chapters: notches on the seek bar, and PgDn jumps to the next one.
    let chapters = h.read(|r| r.panes[0].chapters.clone());
    assert_eq!(chapters.iter().map(|t| t.round()).collect::<Vec<_>>(), vec![0.0, 10.0, 20.0]);
    h.keys("pagedown");
    assert_eq!(h.read(note), crate::i18n::tf("note.chapter", &[("n", "2".into()), ("total", "3".into())]));
    let mut pos = 0.0;
    for _ in 0..100 {
        h.update(|r, cx| r.tick(cx));
        pos = h.read(|r| r.panes[0].time.0);
        if pos >= 9.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!((9.0..15.0).contains(&pos), "PgDn went to {pos}");

    // Over the seek bar, the frame under the pointer shows.
    h.update(|r, cx| r.hover_seek(0, Some(0.75), cx));
    let mut key = None;
    for _ in 0..200 {
        h.settle();
        key = h.read(|r| r.panes[0].preview.as_ref().map(|(k, _)| *k));
        if key.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(matches!(key, Some(22 | 23)), "the frame at 0:22 of 0:30, got {key:?}");
    h.update(|r, cx| r.hover_seek(0, None, cx));
    assert_eq!(h.read(|r| r.panes[0].seek_hover), None);

    // Stop half way: the video is listed to continue, and starts there.
    h.update(|r, _| r.seek_pane(0, 0.5));
    let mut pos = 0.0;
    for _ in 0..100 {
        h.update(|r, cx| r.tick(cx));
        pos = h.read(|r| r.panes[0].time.0);
        if pos > 12.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(pos > 12.0, "seeked to {pos}");
    assert_eq!(h.read(|r| r.lib.continue_entries()), vec![i]);
    assert!(h.read(|r| r.lib.progress(i)).is_some_and(|f| f > 0.3 && f < 0.7));
    // On to 0:18 and straight back to the library, before a tick notes it
    // or the timer (every 5 s) saves it: the place is taken and saved on
    // the way out.
    let mpv_at = |h: &mut Harness| h.read(|r| r.panes[0].video.as_ref().map_or(0.0, |v| v.status().0));
    h.update(|r, _| r.seek_pane(0, 0.6));
    for _ in 0..100 {
        if mpv_at(&mut h) > 16.5 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(mpv_at(&mut h) > 16.5);
    assert!(h.read(|r| r.lib.resume_at(i)).is_some_and(|p| p < 16.5), "not noted yet");
    h.keys("escape");
    h.settle();

    let mut h = h.restart(cx);
    let i = h.read(|r| r.lib.find(&movie)).unwrap();
    assert!(h.read(|r| r.lib.resume_at(i)).is_some_and(|p| p > 16.5), "kept across a restart");
    h.update(|r, cx| r.set_scope(Scope::Continue, cx));
    assert_eq!(h.read(|r| r.shown.clone()), vec![i]);
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.panes[0].time.0) > 16.5, "starts where it stopped");

    // The window closing with the player open (from the system, before
    // the app quits) saves the place too.
    h.update(|r, _| r.seek_pane(0, 0.4));
    for _ in 0..100 {
        if mpv_at(&mut h) > 11.0 && mpv_at(&mut h) < 15.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut h = h.restart(cx);
    let i = h.read(|r| r.lib.find(&movie)).unwrap();
    assert!(h.read(|r| r.lib.resume_at(i)).is_some_and(|p| p > 11.0 && p < 15.0), "saved as the window closed");
}

#[gpui::test]
fn pictures_fade_into_the_next_unless_turned_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.fade), "on by default");
    // `auto`: the slideshow moves on; otherwise the user steps.
    let next = |h: &mut Harness, auto: bool| {
        if auto {
            h.update(|r, cx| {
                r.panes[0].auto_step_next = true;
                r.advance(0, 1, cx);
            });
        } else {
            h.keys("right");
        }
        for _ in 0..100 {
            h.settle();
            if h.read(|r| r.panes[0].shown.is_some() && r.panes[0].shown == r.panes[0].current()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the next picture did not show");
    };
    next(&mut h, true);
    assert!(h.read(|r| r.panes[0].fade_from.is_some()), "in a slideshow the picture before fades out");
    // A step by the user shows the next picture at once.
    next(&mut h, false);
    assert!(h.read(|r| r.panes[0].fade_from.is_none()), "a step by the user does not fade");
    // Turned off: the slideshow replaces pictures at once too.
    h.update(|r, cx| {
        r.fade = false;
        cx.notify();
    });
    next(&mut h, true);
    assert!(h.read(|r| r.panes[0].fade_from.is_none()));
    // The choice is kept for next time.
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.read(|r| !r.fade));
}

#[gpui::test]
fn video_tiles_play_while_the_pointer_rests_on_them(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let clips = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&clips).unwrap();
    let clip = clips.canonicalize().unwrap().join("a.webm");
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&clip));
    let i = i.unwrap();
    // A picture tile does nothing.
    let pic = h.read(|r| r.lib.entries.iter().position(|e| e.kind == crate::media::Kind::Image)).unwrap();
    h.update(|r, cx| r.hover_tile(Some(pic), (96, 96), cx));
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    h.settle();
    assert!(h.read(|r| r.tile_play.is_none()));
    // A video starts only after the pointer rested on it.
    h.update(|r, cx| r.hover_tile(Some(i), (96, 96), cx));
    assert!(h.read(|r| r.tile_play.is_none()), "not at once");
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    let mut frame = false;
    for _ in 0..200 {
        h.settle();
        frame = h.read(|r| r.tile_play.as_ref().is_some_and(|tp| tp.entry == i && tp.frame.is_some()));
        if frame {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(frame, "the tile shows the playing video");
    h.update(|r, cx| r.hover_tile(None, (0, 0), cx));
    assert!(h.read(|r| r.tile_play.is_none()), "stops when the pointer leaves");
}

#[gpui::test]
fn book_tiles_flip_through_their_pages_while_the_pointer_rests_on_them(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/books");
    std::fs::create_dir_all(&dir).unwrap();
    let book = dir.canonicalize().unwrap().join("comic.cbz");
    // Three pages of three colors, to tell which one shows.
    let colors = [[0u8, 0, 220], [0, 200, 0], [220, 0, 0]];
    let pages: Vec<(String, Vec<u8>)> = colors
        .iter()
        .enumerate()
        .map(|(k, bgr)| {
            let mut px = Vec::new();
            for _ in 0..40 * 60 {
                px.extend_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
            }
            let b = crate::pixels::Bgra { width: 40, height: 60, pixels: px };
            (format!("{k}.jpg"), crate::turbo::encode(&b, 95).unwrap())
        })
        .collect();
    let files: Vec<(&str, &[u8])> = pages.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    crate::book::tests::zip_of(&book, &files);
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&book)).unwrap();
    h.update(|r, cx| r.hover_tile(Some(i), (96, 96), cx));
    assert!(h.read(|r| r.tile_play.is_none()), "not at once");
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    // The middle pixel of the page on show, as B, G, R.
    let middle = |h: &mut Harness| {
        h.read(|r| {
            let image = r.tile_play.as_ref().filter(|tp| tp.entry == i)?.frame.as_ref()?.clone();
            let bytes = image.as_bytes(0)?;
            let k = (48 * 96 + 48) * 4;
            Some([bytes[k], bytes[k + 1], bytes[k + 2]])
        })
    };
    let mut seen = Vec::new();
    for _ in 0..400 {
        h.settle();
        if let Some(px) = middle(&mut h) {
            let k = colors.iter().position(|c| (0..3).all(|j| (i32::from(c[j]) - i32::from(px[j])).abs() < 30));
            if seen.last() != Some(&k) {
                seen.push(k);
            }
            if seen.len() >= 4 {
                break;
            }
        }
        h.cx.executor().advance_clock(crate::app::tile_play::TILE_FLIP_PAGE / 5);
        std::thread::sleep(Duration::from_millis(5));
    }
    // The cover, the next pages in turn, then the cover again.
    assert_eq!(seen, vec![Some(0), Some(1), Some(2), Some(0)], "pages shown in turn");
    // The page is whole in the tile: clear at the sides of a tall page.
    let corner = h.read(|r| {
        let image = r.tile_play.as_ref()?.frame.as_ref()?.clone();
        image.as_bytes(0).map(|b| b[3])
    });
    assert_eq!(corner, Some(0), "clear beside the page");
    h.update(|r, cx| r.hover_tile(None, (0, 0), cx));
    assert!(h.read(|r| r.tile_play.is_none()), "stops when the pointer leaves");
}

/// A book tile flipping under the pointer stops once it scrolls out of
/// sight: no pointer-leave reaches a tile that is not drawn, and it went on
/// flipping, and holding its pages, while the grid showed other tiles.
#[gpui::test]
fn a_flipping_book_scrolled_out_of_sight_stops(cx: &mut TestAppContext) {
    let dir = TempDir::new("flip-scroll");
    let lib = long_library(&dir.0);
    let book = lib.join("0-book.cbz");
    let page = |bgr: [u8; 3]| {
        let mut px = Vec::new();
        for _ in 0..40 * 60 {
            px.extend_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
        }
        crate::turbo::encode(&crate::pixels::Bgra { width: 40, height: 60, pixels: px }, 95).unwrap()
    };
    let (p0, p1) = (page([0, 0, 200]), page([0, 200, 0]));
    crate::book::tests::zip_of(&book, &[("0.jpg", &p0), ("1.jpg", &p1)]);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let i = h.wait_for(|r| r.lib.find(&root.join("0-book.cbz"))).unwrap();
    h.settle();
    assert!(h.read(|r| r.thumbs.visible.contains(&i)), "the book is on screen");
    h.update(|r, cx| r.hover_tile(Some(i), (96, 96), cx));
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    let mut flipping = false;
    for _ in 0..200 {
        h.settle();
        flipping = h.read(|r| r.tile_play.as_ref().is_some_and(|tp| tp.entry == i && tp.frame.is_some()));
        if flipping {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(flipping, "the book flips");
    h.update(|r, _| r.list.scroll_to(ListOffset { item_ix: 12, offset_in_item: px(0.0) }));
    h.settle();
    h.settle();
    assert!(h.read(|r| !r.thumbs.visible.contains(&i)), "scrolled out of sight");
    assert!(h.read(|r| r.tile_play.is_none() && r.tile_hovered.is_none()), "stopped");
}

#[gpui::test]
fn a_book_with_no_readable_page_stops_flipping(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/books");
    std::fs::create_dir_all(&dir).unwrap();
    let book = dir.canonicalize().unwrap().join("broken.cbz");
    crate::book::tests::zip_of(&book, &[("0.jpg", b"not a picture"), ("1.jpg", b"nor this")]);
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&book)).unwrap();
    h.update(|r, cx| r.hover_tile(Some(i), (96, 96), cx));
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    let mut stopped = false;
    for _ in 0..200 {
        h.settle();
        stopped = h.read(|r| r.tile_play.is_none() && r.tile_hovered.is_none());
        if stopped {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // The tile keeps its cover, and the screenshot tests do not wait on it.
    assert!(stopped, "gave up on the book");
}

/// A window opened under the pointer does not start the video under it:
/// it waits until the pointer moves. On the screenshot runners' desktop the
/// pointer left by the spec before sometimes rested on the first tile, a
/// video, which played on and the screen never settled.
#[gpui::test]
fn a_tile_under_a_pointer_that_never_moved_waits_for_it_to_move(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/books");
    std::fs::create_dir_all(&dir).unwrap();
    let book = dir.canonicalize().unwrap().join("comic.cbz");
    let page = {
        let b = crate::pixels::Bgra { width: 40, height: 60, pixels: vec![200; 40 * 60 * 4] };
        crate::turbo::encode(&b, 90).unwrap()
    };
    crate::book::tests::zip_of(&book, &[("0.jpg", &page), ("1.jpg", &page)]);
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&book)).unwrap();
    h.update(|r, cx| {
        r.pointer_moved = false;
        r.hover_tile(Some(i), (96, 96), cx);
    });
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    h.settle();
    assert!(h.read(|r| r.tile_play.is_none()), "nothing starts under a still pointer");
    h.update(|r, cx| r.pointer_seen(cx));
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    let mut started = false;
    for _ in 0..200 {
        h.settle();
        started = h.read(|r| r.tile_play.as_ref().is_some_and(|tp| tp.entry == i));
        if started {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(started, "it starts once the pointer moves");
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
    assert_eq!(crate::app::tile_play::flip_pages(3), vec![0, 1, 2]);
    let picks = crate::app::tile_play::flip_pages(100);
    assert_eq!(picks.len(), 12);
    assert_eq!((picks[0], picks[11]), (0, 99));
    assert!(picks.windows(2).all(|w| w[0] < w[1]));
}

/// A rescan asked for while one runs (the file watcher does this) used to
/// find the database already up to date and leave the new file out of the
/// library until something else changed.
#[gpui::test]
fn a_rescan_queued_behind_another_still_shows_the_new_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/trip/late.jpg");
    picture(&path, 40, 30, 7);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| {
        r.rescan(cx);
        r.rescan(cx);
    });
    assert!(h.wait_for(|r| r.lib.find(&path)).is_some(), "the new picture is in the library");
    // The status bar says so.
    assert!(h.read(|r| r.sync_note.clone()).is_some_and(|n| n.contains('1')), "a note about the new file");
}

#[gpui::test]
fn a_locked_view_keeps_zoom_and_pan_for_the_next_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.zoom_pane(0, 3.0, (40.0, -20.0), cx));
    let view = h.read(|r| (r.panes[0].zoom, r.panes[0].pan));
    assert!(view.0 > 2.9, "{view:?}");
    // Unlocked: the next picture starts fitted.
    h.keys("right");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| (r.panes[0].zoom, r.panes[0].pan)), (1.0, (0.0, 0.0)));
    // Locked: zoom and pan stay, and the picture is decoded sharp enough.
    h.update(|r, cx| r.zoom_pane(0, 3.0, (40.0, -20.0), cx));
    h.keys("z right");
    assert!(h.read(|r| r.panes[0].lock_view));
    assert!(h.wait_frame(0));
    let shown = h.wait_for(|r| {
        let p = &r.panes[0];
        (p.frame.is_some() && p.decoded_long > p.px_size.0.max(p.px_size.1)).then_some(())
    });
    assert!(shown.is_some(), "decoded past the screen size for the kept zoom");
    assert_eq!(h.read(|r| (r.panes[0].zoom, r.panes[0].pan)), view);
    // Z again lets go: the next one is fitted.
    h.keys("z right");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.panes[0].zoom), 1.0);
}

#[gpui::test]
fn enlarged_pictures_are_scaled_up_without_smoothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // 16x16 of 1-pixel checks: on screen far past 2x.
    let path = h._dir.0.join("Pictures/trip/pixels.png");
    image::RgbImage::from_fn(16, 16, |x, y| {
        if (x + y) % 2 == 0 { image::Rgb([0, 0, 0]) } else { image::Rgb([255, 255, 255]) }
    })
    .save(&path)
    .unwrap();
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // Fitted, it stays smooth; zoomed in, it is enlarged without smoothing.
    assert!(!h.read(|r| r.panes[0].enlarged()));
    h.update(|r, cx| r.zoom_pane(0, 1.5, (0.0, 0.0), cx));
    assert!(h.read(|r| r.panes[0].enlarged()));
    let cut =
        h.wait_for(|r| r.panes[0].detail.as_ref().map(|(img, _)| (img.size(0), img.as_bytes(0).map(<[u8]>::to_vec))));
    let (size, bytes) = cut.expect("a cut-out at screen size");
    let (w, hgt) = (i32::from(size.width) as usize, i32::from(size.height) as usize);
    assert!(w > 16 * 2 && hgt > 16 * 2, "cut at screen size, not the picture's 16 px: {w}x{hgt}");
    // Hard edges: every pixel is black or white, nothing in between.
    let bytes = bytes.expect("pixels");
    assert!(bytes.as_chunks::<4>().0.iter().all(|p| p[0] < 8 || p[0] > 247), "no smoothed grays");
}

#[gpui::test]
fn zooming_past_8k_shows_the_pictures_own_pixels(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // 9000x300 of 1-pixel stripes: wider than a whole-view decode holds.
    let dir = h._dir.0.join("Pictures/wide");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("stripes.png");
    image::RgbImage::from_fn(
        9000,
        300,
        |x, _| if x % 2 == 0 { image::Rgb([0, 0, 0]) } else { image::Rgb([255, 255, 255]) },
    )
    .save(&path)
    .unwrap();
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path));
    h.update(|r, cx| r.play_in_pane(0, i.unwrap(), cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.panes[0].detail.is_none()), "fitted: the whole view is enough");
    // Actual size: the visible part is cut from the full-size picture.
    h.update(|r, cx| r.toggle_actual_size(0, cx));
    let detail = h.wait_for(|r| r.panes[0].detail.as_ref().map(|(img, n)| (img.size(0), *n)));
    let (size, n) = detail.expect("a cut-out at full detail");
    let (pw, _) = h.read(|r| r.panes[0].px_size);
    // One picture pixel per screen pixel across the pane.
    let cut_w = i32::from(size.width) as f32;
    let span = (n[2] - n[0]) * 9000.0;
    assert!(
        (cut_w - span).abs() <= 1.0 && cut_w <= pw as f32 + 1.0,
        "cut {cut_w} for {span} px of the picture, pane {pw}"
    );
    assert!(h.read(|r| r.panes[0].full_res.is_some()));
    // A new picture lets go of the full-size one.
    h.keys("left");
    assert!(h.read(|r| r.panes[0].full_res.is_none() && r.panes[0].detail.is_none()));
}

#[gpui::test]
fn a_slideshow_in_vertical_scroll_glides_down_and_then_moves_on(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(120, 60, v);
    let path = dir.join("long.cbz");
    comic(&path, (1..=8).map(|k| page(k * 30)));
    picture(&dir.join("zz_after.jpg"), 40, 40, 3);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = crate::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    assert!(h.wait_for(|r| (r.panes[0].strip.len() >= 2).then_some(())).is_some());
    // Frames would keep it gliding between the steps here (the harness
    // draws until nothing asks for another frame), so each step runs the
    // slideshow only inside one update.
    let ph = h.read(|r| r.panes[0].rect.3);
    let (moved, page, due) = h.update(|r, cx| {
        r.panes[0].interval = std::time::Duration::from_secs(5);
        r.panes[0].toggle_slideshow();
        assert!(r.gliding(0));
        // The first frame starts the clock; the next moves the column by
        // the time since, a pane's height per interval: 0.1 s of 5 s is 2%.
        assert!(r.glide_strip(0, cx));
        r.panes[0].glided_at = Some(std::time::Instant::now() - std::time::Duration::from_millis(100));
        assert!(r.glide_strip(0, cx));
        let out = (r.panes[0].scroll, r.panes[0].page, r.panes[0].slide_due());
        r.panes[0].toggle_slideshow();
        out
    });
    assert!((moved - ph * 0.02).abs() < ph * 0.005, "moved {moved} of {ph}");
    assert_eq!(page, 0, "a small step, not a screen");
    assert!(!due, "while it glides, the beat never jumps");
    // At the end it stops, and the beat after that goes on to the next item.
    // (Glided there step by step, the pages decoding between the steps as
    // they would in the app: the end moves as their heights become known.)
    for _ in 0..400 {
        let moved = h.update(|r, cx| {
            r.panes[0].slideshow = true;
            r.panes[0].glided_at = Some(std::time::Instant::now() - std::time::Duration::from_millis(100));
            let m = r.glide_strip(0, cx);
            r.panes[0].slideshow = false;
            m
        });
        if !moved {
            break;
        }
    }
    assert!(h.read(|r| r.panes[0].glide_stopped && r.panes[0].page > 0));
    assert_eq!(h.read(|r| r.panes[0].current()), Some(i), "it waits at the end");
    h.update(|r, cx| {
        r.panes[0].slideshow = true;
        assert!(!r.gliding(0));
        r.panes[0].shown_at = std::time::Instant::now() - std::time::Duration::from_secs(6);
        // What the tick does with a slideshow that is due.
        assert!(r.panes[0].slide_due());
        r.panes[0].auto_step_next = true;
        r.advance(0, 1, cx);
    });
    assert!(h.wait_frame(0));
    assert_ne!(h.read(|r| r.panes[0].current()), Some(i), "then the next item");
    // The next item glides again.
    assert!(!h.read(|r| r.panes[0].glide_stopped));
}

#[gpui::test]
fn a_speed_chosen_from_the_menu_plays_the_videos_after_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| {
        r.pane_menu = Some((0, PaneMenu::Speed));
        r.panes[0].set_speed(1.5);
    });
    assert_eq!(h.read(|r| r.panes[0].speed), 1.5);
    // The keys step from where the menu left it.
    h.update(|r, _| r.panes[0].step_speed(1));
    assert_eq!(h.read(|r| r.panes[0].speed), 2.0);
    h.update(|r, _| r.panes[0].step_speed(0));
    assert_eq!(h.read(|r| r.panes[0].speed), 1.0);
}

/// Back to one pane, a wheel turn or a click on a pane that is gone (gpui
/// sends mouse events to the listeners of the frame before) and the keys
/// after it act on no pane, instead of indexing past the panes.
#[gpui::test]
fn input_for_a_pane_just_removed_is_ignored(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![src.join("trip/img_3.jpg")]);
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.set_split(4, cx);
        r.set_split(1, cx);
        // What the stale listeners of pane 3 do.
        r.set_focus(3);
        r.advance(3, 1, cx);
    });
    assert_eq!(h.read(|r| (r.panes.len(), r.focused)), (1, 0));
    h.keys("space");
    h.keys("right");
}

/// A letter or a digit held with Ctrl (Command on macOS) or Alt is no
/// plain key: Ctrl+S did not start a slideshow on purpose, Ctrl+1 split
/// nothing, Ctrl+C is not the subtitles key.
#[gpui::test]
fn keys_held_with_ctrl_or_alt_are_not_the_plain_keys(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![src.join("trip/img_3.jpg")]);
    assert!(h.wait_frame(0));
    let state = |h: &mut Harness| h.read(|r| (r.panes[0].slideshow, r.panes.len(), r.panes[0].pos, r.show_info));
    let before = state(&mut h);
    // One at a time: two of them could undo each other.
    for k in ["ctrl-s", "alt-s", "ctrl-l", "alt-4", "ctrl-i"] {
        h.keys(k);
        assert_eq!(state(&mut h), before, "{k}");
    }
    // The plain keys still work.
    h.keys("s");
    assert!(h.read(|r| r.panes[0].slideshow));
}

/// The search box had the keys when a picture opened in the viewer (a
/// drop, a click): the box is not drawn there, and Esc, the arrows and
/// Space did nothing until a click.
#[gpui::test]
fn the_viewer_takes_the_keys_from_the_search_box(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.wait_for(|r| r.lib.entries.iter().position(|e| e.path.ends_with("img_0.jpg"))).unwrap();
    h.keys("ctrl-f");
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.screen), Screen::Split);
    h.keys("escape");
    assert_eq!(h.read(|r| r.screen), Screen::Browse, "Esc went back");
}

#[gpui::test]
fn regression_removed_pane_menus_close(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.set_split(4, cx);
        r.pane_menu = Some((3, PaneMenu::Fit));
        r.stars_open = Some(3);
        r.vol_open = Some(3);
        r.picking_for = Some(3);
        r.hover_pane = Some(3);
        r.set_split(1, cx);
        assert!(
            [r.pane_menu.map(|m| m.0), r.stars_open, r.vol_open, r.picking_for, r.hover_pane]
                .iter()
                .all(Option::is_none)
        );
    });
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_generation(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.load_current(1, cx);
        let old = r.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.load_current(1, cx);
        assert_ne!(old, r.panes[1].generation);
        assert!(!r.on_video(1, old, crate::video::Msg::Failed, cx));
        assert!(r.panes[1].error.is_none());
    });
}

fn video_frame(width: u32) -> crate::video::Msg {
    crate::video::Msg::Frame {
        image: crate::pixels::Bgra { width, height: 4, pixels: vec![40; width as usize * 16] },
        strip: None,
        #[cfg(feature = "devtools")]
        epoch: 0,
    }
}

#[gpui::test]
fn regression_frame_before_the_last_was_drawn_shows_once_it_is(cx: &mut TestAppContext) {
    // A paused VR180 video turned by a drag: mpv sends one frame for the
    // new view. When it came before the frame before it was drawn, it was
    // let go and the pane stayed on the old view for good.
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.load_current(0, cx);
        let generation = r.panes[0].generation;
        r.panes[0].frame_drawn.set(true);
        assert!(r.on_video(0, generation, video_frame(4), cx));
        assert!(r.on_video(0, generation, video_frame(6), cx));
        let shown = |r: &Rosier| r.panes[0].frame.as_ref().map(|f| i32::from(f.size(0).width));
        assert_eq!(shown(r), Some(4), "not drawn yet: the first frame stays");
        r.panes[0].frame_drawn.set(true);
        r.show_waiting_frame(generation, cx);
        assert_eq!(shown(r), Some(6), "drawn: the frame that waited goes up");
        assert!(r.panes[0].frame_waiting.is_none());
    });
}

#[gpui::test]
fn regression_replaced_waiting_frame_is_freed_at_once(cx: &mut TestAppContext) {
    // A minimized player: nothing draws the pane, and every new frame
    // replaces the one that waited. That one never reached the renderer,
    // so it is freed at once, not held for the 5 s an uploaded image waits
    // (30 1080p frames a second held that long came to about 1 GiB).
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.load_current(0, cx);
        let generation = r.panes[0].generation;
        r.panes[0].frame_drawn.set(true);
        assert!(r.on_video(0, generation, video_frame(4), cx));
        assert!(r.on_video(0, generation, video_frame(6), cx));
        let replaced = std::sync::Arc::downgrade(&r.panes[0].frame_waiting.as_ref().unwrap().1);
        assert!(r.on_video(0, generation, video_frame(8), cx));
        assert!(replaced.upgrade().is_none(), "a frame that only waited is not kept");
        let stale = std::sync::Arc::downgrade(&r.panes[0].frame_waiting.as_ref().unwrap().1);
        r.panes[0].invalidate();
        let now = r.panes[0].generation;
        r.panes[0].frame_drawn.set(true);
        r.show_waiting_frame(now, cx);
        assert!(stale.upgrade().is_none(), "nor one for an item no longer shown");
    });
}

#[gpui::test]
fn regression_waiting_frame_never_shows_over_another_item(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.load_current(0, cx);
        let old = r.panes[0].generation;
        r.panes[0].frame_drawn.set(true);
        assert!(r.on_video(0, old, video_frame(4), cx));
        assert!(r.on_video(0, old, video_frame(6), cx));
        r.panes[0].invalidate();
        let now = r.panes[0].generation;
        r.panes[0].frame_drawn.set(true);
        r.show_waiting_frame(now, cx);
        assert_eq!(r.panes[0].frame.as_ref().map(|f| i32::from(f.size(0).width)), Some(4));
        assert!(r.panes[0].frame_waiting.is_none(), "let go");
    });
}

fn remove_from_library(r: &mut Rosier, path: &Path, cx: &mut gpui::Context<Rosier>) {
    r.replace_library(
        |lib| {
            let items = lib.entries.iter().filter(|e| e.path != path).cloned().collect();
            lib.set_index(crate::library::Index::build(&lib.sources, items));
        },
        cx,
    );
}

fn ready_color(entry: usize, value: u8) -> crate::pane::Ready {
    let b = crate::pixels::Bgra { width: 8, height: 8, pixels: [value, value, value, 255].repeat(64) };
    crate::pane::Ready {
        entry,
        long: 1280,
        image: crate::render_images::to_render_image(b.clone()).unwrap(),
        strip: b,
        full: (8, 8),
        partial: false,
        complete: true,
    }
}

#[gpui::test]
fn regression_deleted_photo_does_not_relabel_old_pixels(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let i = r.lib.entries.iter().position(|e| e.path.ends_with("img_1.jpg")).unwrap();
        r.play_in_pane(0, i, cx);
    });
    assert!(h.wait_frame(0));
    let (removed, old) = h.read(|r| {
        (r.lib.path(r.panes[0].current().unwrap()).unwrap().to_path_buf(), r.panes[0].frame.clone().unwrap())
    });
    h.update(|r, cx| {
        r.panes[0].clear_ready();
        r.panes[0].decoded_long = u32::MAX;
        remove_from_library(r, &removed, cx);
    });
    assert!(
        h.wait_for(|r| {
            let p = &r.panes[0];
            (p.shown == p.current() && p.frame.is_some()).then_some(())
        })
        .is_some()
    );
    assert!(
        h.read(|r| r.panes[0].frame.as_ref().unwrap().as_bytes(0) != old.as_bytes(0)),
        "replacement must have its own pixels"
    );
}

#[gpui::test]
fn regression_pending_book_follows_its_path(cx: &mut TestAppContext) {
    let dir = TempDir::new("pending-book");
    let src = dir.0.join("books");
    std::fs::create_dir_all(&src).unwrap();
    picture(&src.join("a.png"), 8, 8, 1);
    let page = std::fs::read(src.join("a.png")).unwrap();
    crate::book::tests::zip_of(&src.join("z.cbz"), &[("1.png", &page)]);
    // The library keeps canonical paths (/private/var on macOS, \\?\ on Windows).
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.test_gates.insert("book", rx);
        let i = r.lib.find(&src.join("z.cbz")).unwrap();
        r.play_in_pane(0, i, cx);
    });
    h.update(|r, cx| remove_from_library(r, &src.join("a.png"), cx));
    tx.close();
    assert!(h.wait_for(|r| r.panes[0].book.as_ref().map(|b| b.0)).is_some());
    assert_eq!(h.read(|r| r.panes[0].book.as_ref().unwrap().0), 0);
    assert!(h.wait_frame(0));
}

#[gpui::test]
fn regression_late_prefetch_cannot_fill_another_files_slot(cx: &mut TestAppContext) {
    let dir = TempDir::new("prefetch");
    let src = dir.0.join("pictures");
    for (n, v) in [("a.png", 0), ("b.png", 80), ("c.png", 160)] {
        picture(&src.join(n), 8, 8, v);
    }
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.test_gates.insert("prefetch", rx);
        r.play_in_pane(0, 0, cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| remove_from_library(r, &src.join("b.png"), cx));
    assert!(h.wait_for(|r| r.panes[0].is_ready(1).then_some(())).is_some());
    let completed = h.read(|r| r.test_prefetch_completed);
    tx.close();
    assert!(h.wait_for(|r| (r.test_prefetch_completed > completed).then_some(())).is_some());
    h.keys("right");
    let read = crate::thumb::decode_image(
        &crate::library::tests::entry(3, src.join("c.png").to_str().unwrap(), crate::media::Kind::Image, 1, 1),
        1280,
    )
    .unwrap();
    assert!(h.wait_for(|r| (r.panes[0].shown == Some(1)).then_some(())).is_some());
    let expected = crate::resize::roomy(read.image, read.full, h.read(|r| r.panes[0].decoded_long));
    assert_eq!(h.read(|r| r.panes[0].frame.as_ref().unwrap().as_bytes(0).unwrap().to_vec()), expected.pixels);
}

#[gpui::test]
fn regression_library_replacement_cancels_tile_hover(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.update(|r, cx| {
        r.screen = Screen::Browse;
        r.lib.set_index(crate::library::Index::build(
            &[],
            vec![crate::library::tests::entry(1, "/missing.webm", crate::media::Kind::Video, 1, 1)],
        ));
        r.hover_tile(Some(0), (96, 96), cx);
        remove_from_library(r, Path::new("/missing.webm"), cx);
        assert!(r.tile_hovered.is_none());
    });
    h.cx.executor().advance_clock(crate::app::tile_play::TILE_PLAY_DELAY * 2);
    h.settle();
    assert!(h.read(|r| r.tile_play.is_none()));
}

#[gpui::test]
fn regression_removed_book_reloads_without_a_shown_photo(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    for favorites in [false, true] {
        h.update(|r, cx| {
            let items: Vec<_> = r
                .lib
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.path.parent().is_some_and(|p| p.ends_with("trip")))
                .map(|(i, _)| i)
                .collect();
            let i = items[0];
            if favorites {
                for &i in &items {
                    if !r.lib.is_favorite(i) {
                        r.lib.toggle_favorite(i);
                    }
                }
                r.scope = Scope::Favorites;
            }
            r.play_in_pane(0, i, cx);
            r.set_layout(0, Some(crate::book::Layout::default()), cx);
        });
        assert!(h.wait_frame(0));
        let old = h.read(|r| r.panes[0].generation);
        h.update(|r, cx| {
            assert!(r.panes[0].shown.is_none());
            let i = r.panes[0].current().unwrap();
            if favorites {
                r.toggle_favorite(i, cx);
            } else {
                let path = r.lib.path(i).unwrap().to_path_buf();
                remove_from_library(r, &path, cx);
            }
            assert_ne!(r.panes[0].generation, old, "a displaced book must reload");
            assert!(!r.on_video(0, old, crate::video::Msg::Ended, cx));
        });
    }
}

#[gpui::test]
fn regression_manual_pages_evict_only_unowned_frames(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let id = h.update(|r, cx| {
        let old = ready_color(0, 10);
        let id = old.image.id;
        r.show_ready(0, old, cx);
        r.panes[0].shown = None;
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.show_ready(0, ready_color(0, 20), cx);
        id
    });
    assert!(crate::render_images::DROPPED_IMAGES.with_borrow(|v| v.contains(&id)));
    let id = h.update(|r, cx| {
        let cached = ready_color(0, 30);
        let id = cached.image.id;
        r.panes[0].frame = Some(cached.image.clone());
        r.panes[0].book_ready.push(((vec![], false, 1280, false), cached));
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.show_ready(0, ready_color(0, 40), cx);
        id
    });
    assert!(!crate::render_images::DROPPED_IMAGES.with_borrow(|v| v.contains(&id)));
}

#[gpui::test]
fn regression_removed_pane_evicts_all_distinct_images(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let images = h.update(|r, cx| {
        r.set_split(2, cx);
        let images: Vec<_> = (0..9).map(|i| ready_color(0, i).image).collect();
        let p = &mut r.panes[1];
        p.frame = Some(images[0].clone());
        p.glass = Some(images[1].clone());
        p.fade_from = Some((images[2].clone(), Instant::now()));
        p.detail = Some((images[3].clone(), [0.0; 4]));
        p.preview = Some((0, images[4].clone()));
        p.motion_frame = Some(images[5].clone());
        p.strip.push(crate::pane::StripPage {
            path: PathBuf::new(),
            long: 8,
            image: images[6].clone(),
            glass: ready_color(0, 0).strip,
            full: (8, 8),
            animated: false,
        });
        p.ready.push(crate::pane::Ready { image: images[7].clone(), ..ready_color(0, 0) });
        p.book_ready
            .push(((vec![], false, 1280, false), crate::pane::Ready { image: images[8].clone(), ..ready_color(0, 0) }));
        p.ready.push(crate::pane::Ready { image: images[0].clone(), ..ready_color(1, 0) });
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.set_split(1, cx);
        images
    });
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| {
        for image in images {
            assert_eq!(v.iter().filter(|&&id| id == image.id).count(), 1);
        }
    });
}

#[gpui::test]
fn regression_failed_seek_preview_waits_for_pointer_movement(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.test_gates.insert("seek", rx);
        r.lib.set_index(crate::library::Index::build(
            &[],
            vec![crate::library::tests::entry(1, "/missing.webm", crate::media::Kind::Video, 1, 1)],
        ));
        r.panes[0].items = vec![0];
        r.panes[0].time = (0.0, 60.0);
        r.hover_seek(0, Some(0.5), cx);
    });
    tx.try_send(()).unwrap();
    assert!(h.wait_for(|r| (!r.panes[0].preview_busy || r.test_seek_requests > 1).then_some(())).is_some());
    assert_eq!(h.read(|r| r.test_seek_requests), 1);
    h.update(|r, cx| r.hover_seek(0, Some(0.6), cx));
    assert_eq!(h.read(|r| r.test_seek_requests), 2);
}

#[gpui::test]
fn regression_closing_pip_in_library_pauses_video(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("pip-video");
    let src = dir.0.join("clips");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), src.join("a.webm")).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, cx| r.play_in_pane(0, 0, cx));
    assert!(h.wait_frame(0));
    h.keys("p");
    h.update(|r, cx| r.show_library_for_pip(cx));
    let pip = h.read(|r| r.pip.unwrap());
    h.cx.update(|_, cx| pip.update(cx, |_, window, _| window.remove_window()).unwrap());
    h.settle();
    assert!(h.read(|r| r.pip.is_none()));
    assert!(h.read(|r| r.panes[0].video.as_ref().unwrap().is_paused()));
}

#[gpui::test]
fn regression_removed_video_restarts_and_rejects_old_progress(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    for favorites in [false, true] {
        let dir = TempDir::new("removed-video");
        let src = dir.0.join("clips");
        std::fs::create_dir_all(&src).unwrap();
        for name in ["a.webm", "b.webm"] {
            std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), src.join(name))
                .unwrap();
        }
        let src = src.canonicalize().unwrap();
        let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
        h.update(|r, cx| {
            if favorites {
                r.lib.toggle_favorite(0);
                r.lib.toggle_favorite(1);
                r.scope = Scope::Favorites;
            }
            r.play_in_pane(0, 0, cx);
            // Paused at once: the clip lasts a second, and played to its
            // end it moves on to b by itself before a goes (under coverage
            // on CI).
            r.panes[0].play_pause();
        });
        assert!(h.wait_frame(0));
        h.update(|r, cx| {
            let old = r.panes[0].generation;
            assert!(r.panes[0].shown.is_none());
            if favorites {
                r.toggle_favorite(0, cx);
            } else {
                remove_from_library(r, &src.join("a.webm"), cx);
            }
            let b = r.lib.find(&src.join("b.webm")).unwrap();
            assert_eq!(r.panes[0].current(), Some(b));
            assert_ne!(r.panes[0].generation, old);
            assert!(r.panes[0].video.is_some());
            let position = r.lib.resume_at(b);
            let b_time = r.panes[0].time;
            assert!(!r.on_video(0, old, crate::video::Msg::Ended, cx));
            assert_eq!(r.lib.resume_at(b), position);
            assert_eq!(r.panes[0].time, b_time);
            assert_eq!(r.panes[0].current(), Some(b));
        });
    }
}

/// A video whose file goes while the library is on screen is followed by
/// the next one paused: it does not start playing behind the library.
#[gpui::test]
fn a_video_replaced_behind_the_library_stays_paused(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("hidden-video");
    let src = dir.0.join("clips");
    std::fs::create_dir_all(&src).unwrap();
    for name in ["a.webm", "b.webm"] {
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), src.join(name)).unwrap();
    }
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    h.update(|r, cx| r.play_in_pane(0, 0, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.go_browse(None, cx);
        remove_from_library(r, &src.join("a.webm"), cx);
        assert!(r.panes[0].video.as_ref().is_some_and(crate::video::Video::is_paused), "paused behind the library");
        r.go_split(cx);
        assert!(r.panes[0].video.as_ref().is_some_and(|v| !v.is_paused()), "plays once back in the player");
    });
}

/// gpui takes the active window out of `App` while it handles an event, so
/// an image released on the spot stays in that window's atlas. Every release
/// waits for the event to end instead.
#[gpui::test]
fn regression_detail_and_faded_pictures_are_released_after_the_event(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let (detail, faded) = h.update(|r, cx| {
        let detail = ready_color(0, 10).image;
        let faded = ready_color(0, 20).image;
        let p = &mut r.panes[0];
        p.detail = Some((detail.clone(), [0.0; 4]));
        p.fade_from = Some((faded.clone(), std::time::Instant::now() - crate::app::FADE * 2));
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        // Fitted: the cut-out is no longer wanted.
        r.update_detail(0, cx);
        r.end_fades(cx);
        (detail.id, faded.id)
    });
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| {
        assert!(v.contains(&detail), "the cut-out goes once the view is fitted");
        assert!(v.contains(&faded), "the faded picture goes once its fade ends");
    });
}

fn prepare_detail(p: &mut crate::pane::Pane, entry: usize) {
    p.shown = Some(entry);
    p.frame = Some(ready_color(entry, 10).image);
    p.full = (64, 64);
    p.rect = (0.0, 0.0, 64.0, 64.0);
    p.px_size = (64, 64);
    p.zoom = 2.0;
    assert!(p.wants_detail());
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_detail(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.screen = Screen::Browse;
        r.test_gates.insert("detail", rx);
        let p = &mut r.panes[1];
        prepare_detail(p, 0);
        p.full_res = Some((
            0,
            std::sync::Arc::new(crate::pixels::Bgra { width: 64, height: 64, pixels: vec![20; 64 * 64 * 4] }),
        ));
        r.update_detail(1, cx);
        assert!(r.panes[1].detail_busy);
        let generation = r.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.screen = Screen::Browse;
        assert_ne!(r.panes[1].generation, generation);
        prepare_detail(&mut r.panes[1], 0);
        r.panes[1].detail_busy = true;
    });
    crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
    tx.close();
    assert!(h.wait_for(|r| r.test_decode_completed.get("detail").copied()).is_some());
    assert!(h.read(|r| r.panes[1].detail.is_none()), "old crop must not enter the new pane");
    assert!(h.read(|r| r.panes[1].detail_busy), "old completion must not clear the new request");
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| assert_eq!(v.len(), 1));
}

/// A rescan that moves the picture shown in the list leaves its full-size
/// decode alone, under way or done. An image generator writing files into the
/// folder had it decoded again each time.
#[gpui::test]
fn a_rescan_keeps_the_full_size_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let path = src.join("zoomed.png");
    image::RgbImage::from_pixel(9000, 100, image::Rgb([9, 90, 200])).save(&path).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.test_gates.insert("full_res", rx);
        r.play_in_pane(0, i, cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.toggle_actual_size(0, cx));
    assert_eq!(h.read(|r| r.panes[0].full_res_loading), Some(i));
    let before_it = |h: &mut Harness, name: &str| {
        picture(&src.join(name), 8, 8, 1);
        h.update(|r, cx| r.rescan(cx));
        h.wait_for(|r| r.lib.find(&src.join(name))).unwrap();
        h.read(|r| r.lib.find(&path).unwrap())
    };
    let moved = before_it(&mut h, "a1.png");
    assert_ne!(moved, i);
    tx.close();
    assert!(h.wait_for(|r| r.panes[0].detail.is_some().then_some(())).is_some(), "the decode under way is used");
    let full = |h: &mut Harness| h.read(|r| r.panes[0].full_res.as_ref().map(|(i, b)| (*i, std::sync::Arc::as_ptr(b))));
    let (at, pixels) = full(&mut h).unwrap();
    assert_eq!(at, moved);
    let moved = before_it(&mut h, "a2.png");
    assert_eq!(full(&mut h), Some((moved, pixels)), "the one there is kept");
}

/// The last file of a pane goes while its full-size picture is decoded: the
/// empty pane does not wait for it for good.
#[gpui::test]
fn a_pane_emptied_during_a_full_size_decode_is_done(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let path = src.join("alone/zoomed.png");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(9000, 100, image::Rgb([9, 90, 200])).save(&path).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path)).unwrap();
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.set_scope(Scope::Folder(path.parent().unwrap().to_path_buf()), cx);
        r.test_gates.insert("full_res", rx);
        r.play_in_pane(1, i, cx);
        r.panes[1].items = vec![i];
    });
    assert!(h.wait_frame(1));
    h.update(|r, cx| r.toggle_actual_size(1, cx));
    assert_eq!(h.read(|r| r.panes[1].full_res_loading), Some(i));
    std::fs::remove_file(&path).unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&path).is_none().then_some(())).is_some());
    tx.close();
    h.settle();
    assert_eq!(h.read(|r| r.panes.get(1).and_then(|p| p.full_res_loading)), None);
}

/// A folder dropped in private mode stays listed after the mode, but its
/// thumbnails stay off the disk then too: it is forgotten at the end.
#[gpui::test]
fn a_private_folder_leaves_no_thumbnails_after_the_mode(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("elsewhere");
    picture(&dir.join("secret.png"), 40, 30, 3);
    picture(&dir.join("sub/other.png"), 40, 30, 4);
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.dropped(std::slice::from_ref(&dir), None, cx));
    let dir = dir.canonicalize().unwrap();
    let i = h.wait_for(|r| r.lib.find(&dir.join("secret.png")));
    assert!(i.is_some());
    h.keys("ctrl-shift-n");
    h.keys("escape");
    assert!(!h.read(|r| r.private));
    let old = h.read(|r| r.thumbs.side());
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(dir.clone()), cx);
        // Made again, at a size of their own.
        let gone = r.thumbs.set_side(old + 7);
        crate::render_images::drop_images(gone, cx);
    });
    let made = |r: &Rosier| {
        let i = r.lib.find(&dir.join("secret.png"))?;
        r.thumbs.get(i).is_some().then(|| r.lib.entries[i].clone())
    };
    let entry = h.wait_for(made).expect("its tile is made");
    let side = h.read(|r| r.thumbs.side());
    assert!(crate::thumb::cached(&entry, side).is_none() && crate::thumb::cached(&entry, old + 7).is_none());
    // One of the library's own is kept on disk.
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    let own = h.wait_for(|r| {
        let i = (0..r.lib.entries.len()).find(|&i| r.lib.path(i).unwrap().ends_with("img_1.jpg"))?;
        r.thumbs.get(i).is_some().then(|| r.lib.entries[i].clone())
    });
    let side = h.read(|r| r.thumbs.side());
    assert!(crate::thumb::cached(&own.unwrap(), side).is_some());
    // The folder around it added for good takes it in.
    let around = dir.parent().unwrap().to_path_buf();
    assert!(h.read(|r| r.in_private_source(&entry.path)));
    h.update(|r, cx| r.folders_picked(vec![around], cx));
    assert!(!h.read(|r| r.in_private_source(&entry.path)), "the library's own now");
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_full_resolution(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (tx, rx) = async_channel::unbounded();
    let entry = h.update(|r, cx| {
        r.set_split(2, cx);
        r.screen = Screen::Browse;
        r.test_gates.insert("full_res", rx);
        let entry = r.lib.entries.iter().position(|e| e.path.ends_with("img_1.jpg")).unwrap();
        prepare_detail(&mut r.panes[1], entry);
        r.update_detail(1, cx);
        assert_eq!(r.panes[1].full_res_loading, Some(entry));
        let generation = r.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.screen = Screen::Browse;
        assert_ne!(r.panes[1].generation, generation);
        prepare_detail(&mut r.panes[1], entry);
        r.panes[1].full_res_loading = Some(entry);
        entry
    });
    tx.close();
    assert!(h.wait_for(|r| r.test_decode_completed.get("full_res").copied()).is_some());
    assert!(h.read(|r| r.panes[1].full_res.is_none()), "old pixels must not enter the new pane");
    assert_eq!(h.read(|r| r.panes[1].full_res_loading), Some(entry));
}

fn prepare_strip(p: &mut crate::pane::Pane, entry: usize) {
    p.items = vec![entry];
    p.layout = Some(crate::book::Layout { spread: false, vertical: true, ..Default::default() });
    p.rect = (0.0, 0.0, 600.0, 900.0);
    p.px_size = (600, 900);
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_strip_page(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (tx, rx) = async_channel::unbounded();
    let (new_tx, new_rx) = async_channel::unbounded();
    let path = h.update(|r, cx| {
        r.set_split(2, cx);
        r.screen = Screen::Browse;
        r.test_gates.insert("strip", rx);
        let entry = r.lib.entries.iter().position(|e| e.path.ends_with("img_1.jpg")).unwrap();
        let path = r.lib.entries[entry].path.clone();
        prepare_strip(&mut r.panes[1], entry);
        r.fill_strip(1, cx);
        let generation = r.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.screen = Screen::Browse;
        assert_ne!(r.panes[1].generation, generation);
        prepare_strip(&mut r.panes[1], entry);
        r.test_gates.insert("strip", new_rx);
        // The new pane has its own request for exactly the same path.
        r.fill_strip(1, cx);
        path
    });
    crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
    tx.try_send(()).unwrap();
    assert!(h.wait_for(|r| (r.test_decode_completed.get("strip") == Some(&1)).then_some(())).is_some());
    assert!(h.read(|r| r.panes[1].strip.is_empty()), "old page must not enter the new pane");
    assert!(h.read(|r| r.panes[1].aspects.is_empty()));
    assert_eq!(h.read(|r| r.panes[1].strip_loading.clone()), vec![path]);
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| assert_eq!(v.len(), 1));
    new_tx.close();
    assert!(h.wait_for(|r| (!r.panes[1].strip.is_empty()).then_some(())).is_some());
    assert!(h.read(|r| r.panes[1].strip_loading.is_empty()));
}

#[gpui::test]
fn regression_budget_limited_strip_stops_after_one_redecode(cx: &mut TestAppContext) {
    let dir = TempDir::new("strip-budget");
    let src = dir.0.join("pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("tall.gif"), crate::anim::tests::gif(60, 150, 450, 10)).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    // The library read and the first rescans end before the strip is
    // filled: one landing in between refreshes the pane and its strip.
    assert!(h.wait_for(|r| (r.loaded && !r.indexing && !r.lib.entries.is_empty()).then_some(())).is_some());
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.screen = Screen::Browse;
        r.test_gates.insert("strip", rx);
        prepare_strip(&mut r.panes[0], 0);
        r.fill_strip(0, cx);
    });
    tx.try_send(()).unwrap();
    assert!(h.wait_for(|r| (r.test_decode_completed.get("strip") == Some(&1)).then_some(())).is_some());
    assert_eq!(h.read(|r| r.test_strip_requests), 2, "one redecode after learning the aspect ratio");
    tx.try_send(()).unwrap();
    assert!(h.wait_for(|r| (r.test_decode_completed.get("strip") == Some(&2)).then_some(())).is_some());
    assert_eq!(h.read(|r| i32::from(r.panes[0].strip[0].image.size(0).height)), 225);
    assert_eq!(h.read(|r| r.test_strip_requests), 2, "the memory cap must not cause another request");
    h.update(|r, cx| {
        r.fill_strip(0, cx);
        r.panes[0].px_size = (500, 750);
        r.fill_strip(0, cx);
        assert!(r.panes[0].strip_loading.is_empty());
        assert_eq!(r.test_strip_requests, 2, "same or smaller requests are already satisfied");
        r.panes[0].px_size = (800, 1200);
        r.fill_strip(0, cx);
        assert_eq!(r.test_strip_requests, 3, "a larger request still decodes again");
    });
}

#[gpui::test]
fn regression_vertical_scroll_keeps_ready_image_uploaded(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let id = h.update(|r, cx| {
        r.screen = Screen::Browse;
        let entry = r.lib.entries.iter().position(|e| e.path.ends_with("img_1.jpg")).unwrap();
        let old = ready_color(entry, 10);
        let id = old.image.id;
        let p = &mut r.panes[0];
        p.frame = Some(old.image.clone());
        p.ready.push(old);
        prepare_strip(p, entry);
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.fill_strip(0, cx);
        id
    });
    assert!(h.wait_for(|r| (!r.panes[0].strip.is_empty()).then_some(())).is_some());
    assert!(h.read(|r| r.panes[0].ready.iter().any(|v| v.image.id == id)));
    assert_ne!(h.read(|r| r.panes[0].frame.as_ref().unwrap().id), id);
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| assert!(!v.contains(&id), "ready image is still owned"));
}

#[gpui::test]
fn regression_clear_ready_keeps_fading_image_uploaded(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let (fading, unused) = h.update(|r, cx| {
        let fading = ready_color(0, 10);
        let unused = ready_color(1, 20);
        let ids = (fading.image.id, unused.image.id);
        let p = &mut r.panes[0];
        p.fade_from = Some((fading.image.clone(), Instant::now()));
        p.ready.push(fading);
        p.book_ready.push(((vec![], false, 1280, false), unused));
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        crate::render_images::drop_images(p.clear_ready(), cx);
        ids
    });
    assert!(h.read(|r| r.panes[0].ready.is_empty() && r.panes[0].book_ready.is_empty()));
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| {
        assert!(!v.contains(&fading), "fading image is still owned");
        assert!(v.contains(&unused), "unowned cache images are released");
    });
}

#[gpui::test]
fn glass_backdrop_tracks_resize_without_another_frame(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let before = h.read(|r| r.panes[0].glass.as_ref().unwrap().id);
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    assert!(
        h.wait_for(|r| {
            let p = &r.panes[0];
            let image = p.glass.as_ref()?;
            (image.id != before && i32::from(image.size(0).width) == 1803 && i32::from(image.size(0).height) == 137)
                .then_some(())
        })
        .is_some(),
        "the 2x test display needs a new backdrop even for a still frame"
    );
    let stable = h.read(|r| r.panes[0].glass.as_ref().unwrap().id);
    h.settle();
    assert_eq!(h.read(|r| r.panes[0].glass.as_ref().unwrap().id), stable, "ordinary draws reuse the upload");
}

#[gpui::test]
fn ambient_backdrop_tracks_resize_without_a_new_selection(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // The 2x harness makes 512px tiles, while ambient uses the 320px
    // disk cache. Seed that cache explicitly for this selection.
    let (i, entry) = h.read(|r| {
        r.lib
            .entries
            .iter()
            .enumerate()
            .find(|(_, e)| e.path.extension().is_some_and(|e| e == "png"))
            .map(|(i, e)| (i, e.clone()))
            .unwrap()
    });
    crate::thumb::make(&entry, crate::thumb::SQUARE_PX).unwrap();
    h.update(|r, cx| {
        r.selected = Some(i);
        cx.notify();
    });
    let before = h.wait_for(|r| r.ambient.as_ref().map(|a| a.id)).expect("selection backdrop");
    let selected = h.read(|r| r.selected);
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    // The backdrop covers the library under the title bar (drawn by rosier
    // on some platforms), at the 2x test scale.
    let titlebar = h.read(|r| r.titlebar_h);
    let want = crate::glass::target_size((901.0 * 2.0, (701.0 - titlebar) * 2.0), (4096, 4096));
    assert!(
        h.wait_for(|r| {
            let image = r.ambient.as_ref()?;
            let size = image.size(0);
            (image.id != before && (i32::from(size.width) as u32, i32::from(size.height) as u32) == want).then_some(())
        })
        .is_some(),
        "the library's backdrop must be expanded again after resizing"
    );
    assert_eq!(h.read(|r| r.selected), selected);
    let stable = h.read(|r| r.ambient.as_ref().unwrap().id);
    h.settle();
    assert_eq!(h.read(|r| r.ambient.as_ref().unwrap().id), stable, "ordinary draws reuse the upload");
}

/// Shuffle (R) in a folder read as pages (two side by side in vertical
/// scroll here) keeps the pages: the pictures go in a random order made
/// once, the one on screen first, and pair and follow each other in it.
/// The next R (round and round) puts them back in the list's order. Shuffle used
/// to show one picture at a time instead, the column's picture stretched
/// over the pane at the column's resolution.
#[gpui::test]
fn shuffle_in_vertical_scroll_keeps_the_pages_in_a_random_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let vertical = crate::book::Layout { spread: true, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    assert!(h.read(|r| r.strip_at(0)).is_some(), "a column of pages");
    let (list, on_screen) = h.read(|r| (r.panes[0].items.clone(), r.panes[0].current()));
    // Round and round, then in order, then shuffled.
    h.keys("r");
    assert!(h.read(|r| r.panes[0].stop_at_end && r.panes[0].unshuffled.is_none()));
    h.keys("r");
    let (items, pos, kept) = h.read(|r| (r.panes[0].items.clone(), r.panes[0].pos, r.panes[0].unshuffled.clone()));
    assert!(h.read(|r| r.panes[0].shuffle && !r.panes[0].steps_at_random()));
    assert_eq!(kept.as_ref(), Some(&list), "the list's order kept to go back to");
    let mut sorted = items.clone();
    sorted.sort_unstable();
    let mut want = list.clone();
    want.sort_unstable();
    assert_eq!(sorted, want, "the same pictures");
    assert_eq!((pos, items.first().copied()), (0, on_screen), "the picture on screen first");
    assert!(h.read(|r| r.strip_at(0)).is_some(), "still a column");
    // Round and round: the list's order again, on the same picture.
    h.keys("r");
    assert!(h.read(|r| !r.panes[0].shuffle && !r.panes[0].stop_at_end && r.panes[0].unshuffled.is_none()));
    assert_eq!(h.read(|r| r.panes[0].items.clone()), list);
    assert_eq!(h.read(|r| r.panes[0].current()), on_screen);
    assert!(h.read(|r| r.strip_at(0)).is_some(), "the column again");
}

/// In order, the slideshow stops after the last picture (paused there)
/// instead of going round to the first; round and round, it goes on.
#[gpui::test]
fn in_order_the_slideshow_stops_after_the_last_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let last = h.read(|r| r.panes[0].items.len() - 1);
    h.update(|r, cx| {
        let p = &mut r.panes[0];
        p.jump(last);
        r.load_current(0, cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.panes[0].stop_at_end = true;
        r.panes[0].slideshow = true;
        r.panes[0].paused = false;
        r.panes[0].auto_step_next = true;
        r.advance(0, 1, cx);
    });
    assert_eq!(h.read(|r| r.panes[0].pos), last, "stays on the last");
    assert!(h.read(|r| r.panes[0].paused), "and pauses");
    h.update(|r, cx| {
        r.panes[0].stop_at_end = false;
        r.panes[0].paused = false;
        r.panes[0].auto_step_next = true;
        r.advance(0, 1, cx);
    });
    assert_eq!(h.read(|r| r.panes[0].pos), 0, "round to the first");
    // The only item of its list (a folder with one video) stops too, not
    // starting over.
    h.update(|r, cx| {
        let p = &mut r.panes[0];
        p.items.truncate(1);
        p.jump(0);
        p.stop_at_end = true;
        p.paused = false;
        p.auto_step_next = true;
        r.advance(0, 1, cx);
    });
    assert!(h.read(|r| r.panes[0].paused), "a lone item stops at its end");
}

/// Dragging the gap between the sidebar and the tiles sets the sidebar's
/// width, within its limits, and the next start keeps it.
#[gpui::test]
fn dragging_the_sidebar_edge_sets_its_width(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let none = Modifiers::none();
    // A little right of the gap's middle: the drag goes by how far the
    // pointer moves, not by where it was pressed.
    let (x, y) = (crate::theme::GUTTER + crate::theme::SIDEBAR_W + 6.0, 300.0);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, none);
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    h.cx.simulate_mouse_move(point(px(x + 60.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.sidebar_w), crate::theme::SIDEBAR_W + 60.0);
    h.cx.simulate_mouse_move(point(px(x + 900.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.sidebar_w), crate::theme::SIDEBAR_MAX);
    h.cx.simulate_mouse_move(point(px(x - 900.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.sidebar_w), crate::theme::SIDEBAR_MIN);
    h.cx.simulate_mouse_move(point(px(x - 30.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.sidebar_w), crate::theme::SIDEBAR_W - 30.0);
    h.cx.simulate_mouse_up(point(px(x - 30.0), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    assert!(h.read(|r| r.sidebar_drag.is_none()));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.sidebar_w), crate::theme::SIDEBAR_W - 30.0);
}

/// Dragged well past its narrowest width and let go, the sidebar closes as
/// its button closes it; opened again, it has the width it had before.
#[gpui::test]
fn dragging_the_sidebar_edge_far_left_closes_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let none = Modifiers::none();
    let (x, y) = (crate::theme::GUTTER + crate::theme::SIDEBAR_W + 4.0, 300.0);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, none);
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    // Just past the narrowest width: it stays open, at that width.
    h.cx.simulate_mouse_move(point(px(x - 60.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| (r.sidebar_visible, r.sidebar_w)), (true, crate::theme::SIDEBAR_MIN));
    h.cx.simulate_mouse_move(point(px(x - 200.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert!(h.read(|r| r.sidebar_visible), "it closes when let go, not while dragged");
    h.cx.simulate_mouse_up(point(px(x - 200.0), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    assert!(h.read(|r| !r.sidebar_visible && r.sidebar_drag.is_none()));
    h.update(|r, cx| {
        r.sidebar_visible = true;
        cx.notify();
    });
    assert_eq!(h.read(|r| r.sidebar_w), crate::theme::SIDEBAR_W, "back at the width before the drag");
}

/// Let go short of the closing point, the sidebar stays at its narrowest.
#[gpui::test]
fn a_sidebar_let_go_just_past_its_narrowest_stays_open(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let none = Modifiers::none();
    let (x, y) = (crate::theme::GUTTER + crate::theme::SIDEBAR_W + 4.0, 300.0);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, none);
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    h.cx.simulate_mouse_move(point(px(x - 100.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    h.cx.simulate_mouse_up(point(px(x - 100.0), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    assert_eq!(h.read(|r| (r.sidebar_visible, r.sidebar_w)), (true, crate::theme::SIDEBAR_MIN));
}

/// A narrow window takes the dragged width back from the sidebar, down to
/// its default width, and gives it back when it widens again.
#[gpui::test]
fn a_narrow_window_takes_dragged_width_back_from_the_sidebar(cx: &mut TestAppContext) {
    use crate::theme::{GRID_MIN_W, GUTTER, SIDEBAR_MAX, SIDEBAR_W};
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        r.sidebar_w = SIDEBAR_MAX;
        cx.notify();
    });
    h.cx.simulate_resize(gpui::size(px(640.0), px(600.0)));
    h.settle();
    assert_eq!(h.read(|r| r.sidebar_shown), 640.0 - 3.0 * GUTTER - GRID_MIN_W);
    h.cx.simulate_resize(gpui::size(px(400.0), px(600.0)));
    h.settle();
    assert_eq!(h.read(|r| r.sidebar_shown), SIDEBAR_W);
    h.cx.simulate_resize(gpui::size(px(1400.0), px(900.0)));
    h.settle();
    assert_eq!(h.read(|r| (r.sidebar_w, r.sidebar_shown)), (SIDEBAR_MAX, SIDEBAR_MAX));
}

/// Shuffled pages of a list opened from the library stay in the order
/// made for them when the library changes, and shuffle off brings the
/// list's own order back.
#[gpui::test]
fn regression_a_rescan_keeps_a_shuffled_lists_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let img = h.wait_for(|r| r.lib.find(&src.join("trip/img_3.jpg")).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.open(img, cx));
    assert!(h.read(|r| r.panes[0].listed));
    let order = h.read(|r| r.panes[0].items.clone());
    let mut shuffled = order.clone();
    shuffled.reverse();
    h.update(|r, _| {
        let p = &mut r.panes[0];
        p.shuffle = true;
        p.unshuffled = Some(p.items.clone());
        p.items = shuffled.clone();
    });
    // Something changes elsewhere in the library.
    h.update(|r, cx| {
        r.replace_library(
            |lib| {
                let items = lib.entries.to_vec();
                lib.set_index(crate::library::Index::build(&lib.sources, items));
            },
            cx,
        );
    });
    assert_eq!(h.read(|r| r.panes[0].items.clone()), shuffled, "the order made stays");
    assert!(!h.read(|r| r.panes[0].steps_at_random()), "steps go through it, not at random");
    assert_eq!(h.read(|r| r.panes[0].unshuffled.clone()), Some(order), "shuffle off goes back to the list");
}

/// The same for a pane that goes through its folder (a file opened from
/// the file manager): a rescan made its random order again in the
/// folder's order, the next pages no longer the ones shown before. A file
/// new to the folder joins at the end, and shuffle off brings it in its
/// place.
#[gpui::test]
fn a_rescan_keeps_a_shuffled_folders_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let img = h.wait_for(|r| r.lib.find(&src.join("trip/img_3.jpg")).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.open(img, cx));
    let shuffled = h.update(|r, _| {
        let folder = r.lib.items_for(r.panes[0].source.as_ref().unwrap());
        let p = &mut r.panes[0];
        p.items = folder;
        p.pos = p.items.iter().position(|&k| k == img).unwrap();
        p.listed = false;
        p.shuffle = true;
        p.unshuffled = Some(p.items.clone());
        p.items.reverse();
        p.items.iter().filter_map(|&k| r.lib.path(k)).map(Path::to_path_buf).collect::<Vec<_>>()
    });
    let added = src.join("trip/img_9.jpg");
    picture(&added, 20, 20, 9);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&added).filter(|_| !r.indexing)).is_some());
    h.settle();
    let names = |h: &mut Harness, items: fn(&crate::pane::Pane) -> Vec<usize>| {
        h.read(|r| items(&r.panes[0]).iter().filter_map(|&k| r.lib.path(k)).map(Path::to_path_buf).collect::<Vec<_>>())
    };
    let now = names(&mut h, |p| p.items.clone());
    assert_eq!(now[..shuffled.len()], shuffled[..], "the order made stays");
    assert_eq!(now.last(), Some(&added), "the new file at the end");
    let list = names(&mut h, |p| p.unshuffled.clone().unwrap_or_default());
    assert!(list.contains(&added), "shuffle off has the new file: {list:?}");
}

/// Presses the left button at `at`, then lets it go right after a rescan
/// that took the file `gone` out, before the window is drawn again.
fn click_across_a_rescan(h: &mut Harness, at: gpui::Point<gpui::Pixels>, gone: i64) {
    h.cx.simulate_mouse_down(at, gpui::MouseButton::Left, Modifiers::none());
    let view = h.view.clone();
    h.cx.update(|window, cx| {
        view.update(cx, |r, cx| {
            r.replace_library(
                |lib| {
                    let left = lib.entries.iter().filter(|e| e.id != gone).cloned().collect();
                    lib.set_index(crate::library::Index::build(&lib.sources, left));
                },
                cx,
            );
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

/// Dates read from a large folder with the grid sorted by them. The grid is
/// put in order at once, then twice a second at most and at the end, not
/// every 256 dates.
#[gpui::test]
fn the_grid_is_not_sorted_again_for_every_few_dates(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let one = std::fs::read(src.join("trip/img_1.jpg")).unwrap();
    std::fs::create_dir_all(src.join("many")).unwrap();
    for k in 0..1500 {
        std::fs::write(src.join(format!("many/{k:04}.jpg")), &one).unwrap();
    }
    let (before, started) = (h.read(|r| r.test_recomputed), Instant::now());
    h.update(|r, cx| {
        r.sort = crate::library::SortBy::Taken;
        r.rescan(cx);
    });
    assert!(h.wait_for(|r| (r.lib.entries.len() > 1500).then_some(())).is_some());
    assert!(h.wait_for(|r| r.lib.without_taken().is_empty().then_some(())).is_some());
    h.settle();
    let sorted = h.read(|r| r.test_recomputed) - before;
    // Once for the rescan, for the first dates and at the end.
    let most = 3 + (started.elapsed().as_millis() / 500) as usize;
    assert!(sorted <= most, "listed {sorted} times, {most} at most");
    let dates: Vec<_> = h.read(|r| r.shown.iter().map(|&i| r.lib.entries[i].mtime).collect());
    assert!(dates.is_sorted_by(|a, b| a >= b), "in order at the end");
}

/// A pane opened from a list of the whole library follows each file to its
/// new place without searching for it by its path.
#[gpui::test]
fn a_rescan_moves_a_long_list_without_searching_for_each_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let img = h.read(|r| r.lib.sources[0].path.join("trip/img_2.jpg"));
    let at = h.wait_for(|r| r.lib.find(&img).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.open(at, cx));
    assert!(h.wait_frame(0));
    let compared = h.update(|r, cx| {
        let model = r.lib.entries[at].clone();
        let mut entries = r.lib.entries.to_vec();
        entries.extend((0..2000).map(|k| crate::media::Entry {
            id: 10_000 + k,
            path: img.with_file_name(format!("z{k:04}.jpg")),
            ..model.clone()
        }));
        entries.sort_by(|a, b| crate::media::natural_cmp(&a.path, &b.path));
        r.lib.set_index(crate::library::Index::build(&r.lib.sources, entries.clone()));
        let p = &mut r.panes[0];
        p.items = (0..entries.len()).rev().collect();
        p.listed = true;
        p.pos = p.items.iter().position(|&i| entries[i].path == img).unwrap();
        // One file at the front goes: every place moves up.
        let index = crate::library::Index::build(&r.lib.sources, entries[1..].to_vec());
        crate::media::COMPARES.set(0);
        r.replace_library(|lib| lib.set_index(index), cx);
        crate::media::COMPARES.get()
    });
    let (shown, order) = h.read(|r| {
        let p = &r.panes[0];
        (p.current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf), p.items.is_sorted_by(|a, b| a > b))
    });
    assert_eq!(shown, Some(img));
    assert!(order, "in the order it had");
    assert!(compared < 500, "{compared} paths compared for 2000 files");
}

/// Tiles resized around the pointer just as a rescan takes away a file
/// before them: the tile under the pointer is still the one kept in place.
#[gpui::test]
fn resizing_tiles_as_a_rescan_lands_keeps_the_tile_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    h.update(|r, cx| {
        let (y, i) = (0..40)
            .map(|k| k as f32 * 20.0)
            .find_map(|y| r.anchor_at(crate::theme::GRID_PAD + 1.0, y).filter(|a| a.0 > 0).map(|a| (y, a.0)))
            .expect("a second row");
        let path = r.lib.path(i).unwrap().to_path_buf();
        r.resize_tiles(1.2, crate::theme::GRID_PAD + 1.0, y);
        let left = r.lib.entries[1..].to_vec();
        r.replace_library(|lib| lib.set_index(crate::library::Index::build(&lib.sources, left)), cx);
        let anchor = r.resize_anchor.expect("a tile to keep in place");
        assert_eq!((r.lib.path(anchor.0), anchor.2), (Some(path.as_path()), y));
        // The tile itself gone: the view stays where it was scrolled.
        r.resize_tiles(1.2, crate::theme::GRID_PAD + 1.0, y);
        let at = r.resize_anchor.unwrap().0;
        let mut left = r.lib.entries.to_vec();
        left.remove(at);
        r.replace_library(|lib| lib.set_index(crate::library::Index::build(&lib.sources, left)), cx);
        assert!(r.resize_anchor.is_none() && r.scroll_keep.is_some());
    });
}

/// A bookmark made just before quitting goes with the folder dropped in
/// private mode: it is kept by path, and one saved after the folder was
/// forgotten stayed.
#[gpui::test]
fn a_bookmark_made_as_rosier_quits_goes_with_the_private_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    std::fs::create_dir_all(&secret).unwrap();
    crate::book::tests::zip_of(&secret.join("a.cbz"), &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    let book = secret.canonicalize().unwrap().join("a.cbz");
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.dropped(std::slice::from_ref(&secret), None, cx));
    assert!(h.wait_for(|r| r.lib.find(&book).filter(|_| !r.indexing)).is_some());
    h.keys("ctrl-shift-n");
    h.update(|r, _| {
        r.save(crate::app::Mark::Bookmarks(book.clone(), vec![(1, true)]));
        r.forget_private_sources();
    });
    let mut h = h.restart(cx);
    let conn = crate::db::open(&h.read(|r| r.db_path.clone())).unwrap();
    assert!(crate::db::bookmarks(&conn).unwrap().is_empty());
    assert!(crate::db::sources(&conn).unwrap().iter().all(|s| !book.starts_with(&s.path)));
}

/// "Add folder" in private mode, on a folder around the library's own. It is
/// added for good, as outside private mode, and the library's files keep
/// their stars after a restart.
#[gpui::test]
fn a_folder_picked_in_private_mode_around_the_library_keeps_its_stars(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.lib.sources[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.lib.find(&photo).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.set_rating(i, 5, cx));
    let parent = h.read(|r| r.lib.sources[0].path.parent().unwrap().to_path_buf());
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.folders_picked(vec![parent.clone()], cx);
    });
    assert!(h.wait_for(|r| (!r.indexing && r.lib.sources[0].path == parent).then_some(())).is_some());
    let db = h.read(|r| r.db_path.clone());
    // What a next start does.
    let c = crate::db::open(&db).unwrap();
    crate::db::forget_private_sources(&c).unwrap();
    drop(c);
    let mut h = h.restart(cx);
    let i = h.wait_for(|r| r.lib.find(&photo).filter(|_| !r.indexing)).expect("the photo is still there");
    assert_eq!(h.read(|r| r.lib.rating(i)), 5);
}

/// A new file that another rosier on the same library put in the index
/// first shows here too (#308).
#[gpui::test]
fn a_file_another_rosier_found_first_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let before = h.read(|r| r.lib.entries.len());
    h.update(|r, _| r.hold_rescans = true);
    let file = h._dir.0.join("Pictures/trip/found_first.jpg");
    picture(&file, 20, 20, 1);
    // The other one scans first.
    let (db, source) = h.read(|r| (r.db_path.clone(), r.lib.sources[0].clone()));
    let found = crate::db::sync_source(&mut crate::db::open(&db).unwrap(), &source).unwrap();
    assert_eq!(found.added, 1);
    h.update(|r, cx| {
        r.hold_rescans = false;
        r.rescan(cx);
    });
    let shown = h.wait_for(|r| (r.lib.entries.len() == before + 1).then_some(()));
    assert!(shown.is_some(), "the file the other one found is missing here");
}

/// A folder another rosier on the same library shows in private mode is not
/// listed here, at the start or after a rescan.
#[gpui::test]
fn a_folder_private_in_another_rosier_is_not_shown(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("Secret");
    picture(&secret.join("s.png"), 20, 20, 1);
    let file = secret.canonicalize().unwrap().join("s.png");
    let db = h.read(|r| r.db_path.clone());
    let mut c = crate::db::open(&db).unwrap();
    crate::db::add_source_in(&c, &secret, true).unwrap();
    let src = crate::db::sources(&c).unwrap().into_iter().find(|s| file.starts_with(&s.path)).unwrap();
    crate::db::sync_source(&mut c, &src).unwrap();
    let new = h.read(|r| r.lib.sources[0].path.join("trip/new.jpg"));
    picture(&new, 20, 20, 2);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&new)).is_some());
    let seen = |r: &Rosier| (r.lib.sources.len(), r.lib.find(&file).is_some());
    assert_eq!(h.read(seen), (1, false), "after a rescan");
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.indexing && r.lib.find(&new).is_some()).then_some(())).is_some());
    assert_eq!(h.read(seen), (1, false), "at the start");
    // Added here outside private mode, it is the library's.
    h.update(|r, cx| r.dropped(std::slice::from_ref(&secret), None, cx));
    assert!(h.wait_for(|r| r.lib.find(&file)).is_some());
}

/// The bookmarks of a book opened in private mode are drawn in its menu and
/// leave no picture in the cache.
#[gpui::test]
fn bookmarks_made_in_private_mode_leave_no_thumbnail(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.lib.sources[0].path.join("private-marks.cbz"));
    let page = {
        let b = crate::pixels::Bgra { width: 40, height: 60, pixels: vec![90; 40 * 60 * 4] };
        crate::turbo::encode(&b, 90).unwrap()
    };
    crate::book::tests::zip_of(&path, &[("0.jpg", &page), ("1.jpg", &page)]);
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.open(i, cx);
    });
    assert!(h.wait_frame(0));
    let marks = std::collections::BTreeSet::from([0]);
    h.update(|r, cx| {
        r.lib.bookmarks.insert(path.clone(), marks.into_iter().collect());
        r.make_bookmark_thumbs(0, cx);
    });
    assert!(h.wait_for(|r| r.bookmark_thumbs.values().any(Option::is_some).then_some(())).is_some(), "it is drawn");
    let entry = h.read(|r| crate::book::page_entry(&r.lib.entries[r.lib.find(&path).unwrap()], "0.jpg"));
    assert!(crate::thumb::cached(&entry, 96).is_none(), "and not kept");
}

/// A motion photo opened in private mode leaves no copy of its video in the
/// cache.
#[gpui::test]
fn a_motion_photo_opened_in_private_mode_leaves_no_video(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let mp4 = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4")).unwrap();
    let path = h.read(|r| r.lib.sources[0].path.join("PXL_private.MP.jpg"));
    std::fs::write(&path, crate::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let i = h.wait_for(|r| r.lib.find(&path).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.open(i, cx);
    });
    assert!(h.wait_frame(0));
    h.settle();
    let clip = crate::motion::find(&path).unwrap();
    assert_eq!(crate::motion::playable(&path, &clip, false), None, "no copy was made");
    crate::motion::playable(&path, &clip, true).expect("one is made outside private mode");
}

/// Menus left open as what they belong to goes: the keys work all the same.
#[gpui::test]
fn a_menu_no_longer_drawn_gives_the_keys_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    // The top bar's "…" in a window made wide, and menus of the viewer once
    // the library shows.
    h.update(|r, cx| {
        r.top_more = true;
        cx.notify();
    });
    h.settle();
    assert!(!h.read(|r| r.menu_open()), "the window is not narrow");
    h.update(|r, cx| {
        r.pane_menu = Some((0, PaneMenu::More));
        r.pane_menu = Some((0, PaneMenu::Fit));
        r.go_browse(None, cx);
    });
    h.settle();
    assert!(!h.read(|r| r.menu_open()));
    // The bar's "…" over a video that ends.
    h.update(|r, cx| {
        r.go_split(cx);
        r.pane_menu = Some((0, PaneMenu::More));
        r.vol_open = Some(0);
        r.slider_held = Some("vol-0".into());
        let playing = r.panes[0].generation;
        r.on_video(0, playing, crate::video::Msg::Ended, cx);
        assert!(r.pane_menu.is_none() && r.vol_open.is_none() && r.slider_held.is_none());
    });
}

/// A slider held in a pane that goes (1 pressed while dragging) lets go at
/// the next move, and what is still sent to the pane does nothing.
#[gpui::test]
fn a_slider_held_in_a_pane_that_goes_lets_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.slider_held = Some("seek-1".into());
        r.set_split(1, cx);
        r.seek_pane(1, 0.5);
        r.seek_pane_by(1, 5.0);
    });
    h.settle();
    h.cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.slider_held.is_none()));
}

/// A picture rosier is started on is in its pane from the first frame,
/// before the database or its folder is read. The rest of the folder comes
/// around it after, and a file of the library keeps its stars.
#[gpui::test]
fn a_picture_given_at_the_start_waits_for_no_list(cx: &mut TestAppContext) {
    for outside in [true, false] {
        let mut h = Harness::open(cx, true);
        let trip = h.read(|r| r.lib.sources[0].path.join("trip"));
        let folder = if outside { h._dir.0.join("Downloads") } else { trip };
        if outside {
            for k in 1..=3 {
                picture(&folder.join(format!("img_{k}.jpg")), 40, 30, k);
            }
        }
        let file = folder.canonicalize().unwrap().join("img_2.jpg");
        if let Some(i) = h.wait_for(|r| (!r.indexing).then(|| r.lib.find(&file))).unwrap() {
            h.update(|r, cx| r.set_rating(i, 4, cx));
        }
        h.settle();
        let Harness { cx: mut old, _dir: dir, view } = h;
        drop(view);
        old.update(|window, _| window.remove_window());
        old.run_until_parked();
        let db_path = dir.0.join("data/rosier.db");
        let args = vec![file.clone()];
        let early = crate::viewer::Early::start(&args, &db_path);
        let mut at_once = None;
        let window = cx.add_window(|_, cx| {
            let r = Rosier::new(db_path, args, early, cx);
            at_once = Some((r.screen, r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf)));
            r
        });
        assert_eq!(at_once, Some((Screen::Split, Some(file.clone()))), "outside {outside}");
        let view = window.root(cx).unwrap();
        let mut h = Harness { view, cx: VisualTestContext::from_window(window.into(), cx), _dir: dir };
        assert!(h.wait_frame(0));
        let around = h.wait_for(|r| (!r.indexing && r.loaded && r.panes[0].items.len() >= 3).then_some(()));
        assert!(around.is_some(), "the rest of the folder comes");
        let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
        assert_eq!(shown, Some(file.clone()));
        assert_eq!(h.read(|r| r.lib.rating(r.lib.find(&file).unwrap())), if outside { 0 } else { 4 });
    }
}

/// A book rosier is started on is read from the start of the program on. One
/// of the library opens where it was left all the same, in its layout.
#[gpui::test]
fn a_book_given_at_the_start_opens_where_it_was_left(cx: &mut TestAppContext) {
    for (in_library, left_at) in [(false, 0), (true, 0), (true, 4)] {
        let mut h = Harness::open(cx, true);
        let src = h.read(|r| r.lib.sources[0].path.clone());
        let folder = if in_library { src.join("shelf") } else { h._dir.0.canonicalize().unwrap().join("Downloads") };
        let page = png(40, 60, 7);
        for name in ["a.cbz", "b.cbz", "c.cbz"] {
            comic(&folder.join(name), std::iter::repeat_n(page.clone(), 8));
        }
        let file = folder.join("b.cbz");
        if in_library {
            h.update(|r, cx| r.rescan(cx));
            let i = h.wait_for(|r| r.lib.find(&file).filter(|_| !r.indexing)).unwrap();
            h.update(|r, cx| r.play_in_pane(0, i, cx));
            assert!(h.wait_frame(0));
            let layout = crate::book::Layout { spread: false, ..Default::default() };
            h.update(|r, cx| {
                r.set_layout(0, Some(layout), cx);
                r.go_to_page(0, left_at, cx);
            });
            assert!(h.wait_frame(0));
            h.update(|r, _| r.save_watch());
            h.settle();
        }
        let Harness { cx: mut old, _dir: dir, view } = h;
        drop(view);
        old.update(|window, _| window.remove_window());
        old.run_until_parked();
        let db_path = dir.0.join("data/rosier.db");
        let args = vec![file.clone()];
        let early = crate::viewer::Early::start(&args, &db_path);
        assert!(early.is_some());
        let window = cx.add_window(|_, cx| Rosier::new(db_path, args, early, cx));
        let view = window.root(cx).unwrap();
        let mut h = Harness { view, cx: VisualTestContext::from_window(window.into(), cx), _dir: dir };
        assert!(h.wait_frame(0));
        let here = |r: &Rosier| {
            let p = &r.panes[0];
            let book = p.book.as_ref().and_then(|(b, pages)| Some((r.lib.path(*b)?.to_path_buf(), pages.len())));
            (book, p.page, p.layout.map(|l| l.spread))
        };
        let wanted = (Some((file.clone(), 8)), left_at, Some(!in_library));
        assert_eq!(h.read(here), wanted, "in the library: {in_library}");
        let around = h.wait_for(|r| (!r.indexing && r.loaded && r.panes[0].items.len() >= 3).then_some(()));
        assert!(around.is_some(), "the rest of the folder comes");
        h.settle();
        assert_eq!(h.read(here), wanted, "still, with the folder around it");
        assert!(h.read(|r| r.early.is_none() && r.early_page.is_none() && r.panes[0].frame.is_some()));
    }
}

/// Two folders, one of which cannot be saved to the database. The other's
/// new file shows, with the error, instead of staying in the database alone.
#[gpui::test]
fn a_rescan_that_fails_on_one_folder_shows_what_the_others_have(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let second = h._dir.0.join("Second");
    picture(&second.join("s.png"), 20, 20, 1);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&second), None, cx));
    assert!(h.wait_for(|r| (r.lib.sources.len() == 2 && !r.indexing).then_some(())).is_some());
    let (db, id) = h.read(|r| (r.db_path.clone(), r.lib.sources[1].id));
    crate::db::open(&db)
        .unwrap()
        .execute_batch(&format!(
            "CREATE TRIGGER full BEFORE INSERT ON item WHEN new.source_id = {id}
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
        ))
        .unwrap();
    let new = src.join("trip/new.jpg");
    picture(&new, 20, 20, 2);
    picture(&second.join("t.png"), 20, 20, 3);
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| r.lib.find(&new)).is_some(), "the first folder's new file shows");
    let note = h.read(|r| r.sync_note.clone()).unwrap_or_default();
    assert!(note.contains("disk full"), "and the error: {note:?}");
}

/// A library indexed before the nanoseconds of a file's time were kept. The
/// first scan reads them, and the list on screen has them too.
#[gpui::test]
fn a_rescan_brings_the_nanoseconds_of_an_older_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.lib.sources[0].path.join("trip/img_2.jpg"));
    let ns = |r: &Rosier| r.lib.find(&file).map(|i| r.lib.entries[i].mtime_ns);
    let known = h.wait_for(|r| ns(r).filter(|_| !r.indexing)).unwrap();
    if known == 0 {
        return; // a file system that keeps whole seconds
    }
    let db = h.read(|r| r.db_path.clone());
    crate::db::open(&db).unwrap().execute_batch("UPDATE item SET mtime_ns = 0").unwrap();
    h.update(|r, _| {
        let old = r.lib.entries.iter().map(|e| crate::media::Entry { mtime_ns: 0, ..e.clone() }).collect();
        r.lib.set_index(crate::library::Index::build(&r.lib.sources, old));
    });
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert_eq!(h.read(ns), Some(known));
}

/// A click on a tile as a rescan takes away a file listed before it opens
/// the file that was clicked, not the one now at its place in the list.
#[gpui::test]
fn a_click_as_a_rescan_lands_opens_the_file_clicked(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let size = h.cx.update(|window, _| window.viewport_size());
    let at = point(size.width / 2.0, size.height / 3.0);
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    let clicked = h.read(|r| r.selected.and_then(|i| r.lib.path(i)).map(Path::to_path_buf)).expect("a tile is there");
    h.update(|r, cx| r.go_browse(None, cx));
    let (first, place) = h.read(|r| (r.lib.entries[0].id, r.lib.find(&clicked).unwrap()));
    assert!(place > 0, "a file is listed before it");
    click_across_a_rescan(&mut h, at, first);
    let opened = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(opened, Some(clicked));
}

/// The same on the filmstrip.
#[gpui::test]
fn a_filmstrip_click_as_a_rescan_lands_shows_the_file_clicked(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let ((x0, y0, w, ph), pos, n) = h.read(|r| (r.panes[0].rect, r.panes[0].pos, r.panes[0].items.len()));
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    let slots = crate::ui_filmstrip::strip_slots(w, n);
    let (centre, _, _) = crate::ui_filmstrip::strip_window(pos, n, slots, 0.0);
    let k = pos + 2;
    let at = point(px(x0 + w / 2.0 + (k as f32 - centre) * 62.0), px(y0 + ph - 108.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    let (clicked, gone) = h.read(|r| {
        let items = &r.panes[0].items;
        (r.lib.entries[items[k]].path.clone(), r.lib.entries[items[0]].id)
    });
    assert!(pos > 0, "a file is listed before the one shown");
    click_across_a_rescan(&mut h, at, gone);
    let shown = h.read(|r| r.panes[0].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(shown, Some(clicked));
}

/// A drive not plugged in at start and plugged in while the library is on
/// screen is read: its files show without opening anything.
#[gpui::test]
fn regression_a_drive_plugged_in_while_browsing_is_read(cx: &mut TestAppContext) {
    let h = Harness::open(cx, true);
    let src = h._dir.0.join("Pictures");
    let away = h._dir.0.join("Unplugged");
    std::fs::rename(&src, &away).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.indexing && r.lib.entries.is_empty()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    std::fs::rename(&away, &src).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.read(|r| r.lib.entries.is_empty()) && Instant::now() < deadline {
        h.update(|r, cx| {
            r.ticks = 149;
            r.tick(cx);
        });
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(h.read(|r| r.lib.entries.len()), 11, "the drive's files show");
}

/// A drive taken out of its fixed mount point leaves the empty folder.
/// rosier does not read it, so the drive's files stay in the library (with
/// their stars and places) and are not taken for gone, and the folder
/// shows as missing. Watching afresh, for another source, keeps it so.
#[gpui::test]
fn regression_an_empty_mount_point_is_not_read(cx: &mut TestAppContext) {
    use crate::library::SourceIssue;
    let mut h = Harness::open(cx, true);
    let (id, src) = h.read(|r| (r.lib.sources[0].id, r.lib.sources[0].path.clone()));
    assert!(h.wait_for(|r| (!r.indexing && r.lib.entries.len() == 11).then_some(())).is_some(), "loaded");
    h.update(|r, _| r.watch.as_ref().expect("the sources are watched").set_away(&src));
    // Taken out, the drive leaves an empty folder.
    let moved = src.with_file_name("OnTheDrive");
    std::fs::rename(&src, &moved).unwrap();
    std::fs::create_dir_all(&src).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let issue = h.wait_for(|r| r.lib.source_issues.get(&id).copied());
    assert_eq!(issue, Some(SourceIssue::Missing));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert_eq!(h.read(|r| r.lib.entries.len()), 11, "the drive's files are not taken for gone");
    let _ = std::fs::remove_dir_all(&moved);
}

/// A drive taken out and plugged in again while rosier runs is read and
/// watched again, and its files show without a restart.
#[gpui::test]
fn regression_a_drive_plugged_in_again_is_read(cx: &mut TestAppContext) {
    use crate::library::SourceIssue;
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &to.join(e.file_name()));
            } else {
                std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }
    let mut h = Harness::open(cx, true);
    let (id, src) = h.read(|r| (r.lib.sources[0].id, r.lib.sources[0].path.clone()));
    assert!(h.wait_for(|r| (!r.indexing && r.lib.entries.len() == 11).then_some(())).is_some(), "loaded");
    let ready = h.read(|r| r.watch.as_ref().map(crate::watch::Watch::ready)).expect("the sources are watched");
    assert!(ready.recv_blocking().is_err());
    let away = src.with_file_name("Unplugged");
    std::fs::rename(&src, &away).unwrap();
    h.update(|r, cx| r.rescan(cx));
    let issue = h.wait_for(|r| r.lib.source_issues.get(&id).copied());
    assert_eq!(issue, Some(SourceIssue::Missing));
    // The rescan the watch asks for on the folder going away is done too.
    std::thread::sleep(Duration::from_secs(1));
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    // Plugged in again, as the same files in a folder the old watch never saw.
    copy(&away, &src);
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.read(|r| r.lib.source_issues.contains_key(&id)) && Instant::now() < deadline {
        h.update(|r, cx| {
            r.ticks = 149;
            r.tick(cx);
        });
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(h.wait_for(|r| (!r.indexing && r.lib.source_issues.is_empty()).then_some(())).is_some(), "back");
    assert_eq!(h.read(|r| r.lib.entries.len()), 11, "the drive's files show");
    // Watched again, so a new file shows without a rescan asked for.
    let ready = h.read(|r| r.watch.as_ref().map(crate::watch::Watch::ready)).expect("the sources are watched");
    assert!(ready.recv_blocking().is_err());
    picture(&src.join("trip/new.jpg"), 32, 32, 7);
    assert!(h.wait_for(|r| r.lib.find(&src.join("trip/new.jpg"))).is_some(), "the new file shows");
}

/// A scan that ends while another is queued (files still being copied in)
/// shows what it found: a library that keeps changing still updates.
#[gpui::test]
fn regression_a_scan_with_another_queued_still_shows_its_files(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    assert!(h.wait_for(|r| (!r.indexing && !r.lib.entries.is_empty()).then_some(())).is_some(), "loaded");
    picture(&src.join("trip/new.jpg"), 32, 32, 7);
    h.update(|r, cx| {
        r.rescan(cx);
        // A change arrives during the scan; the scan it queues has not
        // run yet when this one ends.
        r.rescan(cx);
        assert!(r.rescan_again);
        r.hold_rescans = true;
    });
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert!(h.read(|r| r.lib.find(&src.join("trip/new.jpg")).is_some()), "the new file shows");
}

/// A picture from another folder dropped on pane 2 opens there; what pane 1
/// shows stays.
#[gpui::test]
fn regression_a_picture_dropped_on_one_pane_leaves_the_other(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let first = src.join("trip/img_2.jpg");
    let img = h.wait_for(|r| r.lib.find(&first).filter(|_| !r.indexing)).unwrap();
    h.update(|r, cx| r.open(img, cx));
    assert!(h.wait_frame(0));
    h.keys("2");
    assert_eq!(h.read(|r| r.panes.len()), 2);
    let other = h._dir.0.join("Elsewhere/new.jpg");
    picture(&other, 32, 32, 3);
    h.update(|r, cx| r.dropped(std::slice::from_ref(&other), Some(1), cx));
    assert!(h.wait_frame(1));
    let shown = |r: &Rosier, ix: usize| r.panes[ix].current().and_then(|i| r.lib.path(i)).map(Path::to_path_buf);
    assert_eq!(h.read(|r| shown(r, 0)), Some(first), "pane 1 still shows its picture");
    assert_eq!(h.read(|r| shown(r, 1)), Some(other.canonicalize().unwrap()));
}

/// A video written over while it plays (a new export under the same name)
/// keeps playing the old one; where it is in that one is not recorded as
/// the new file's.
#[gpui::test]
fn regression_a_video_written_over_while_playing_records_nothing_for_the_new_file(cx: &mut TestAppContext) {
    if !crate::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("rewritten-video");
    let src = dir.0.join("clips");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip.webm"), src.join("a.webm")).unwrap();
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, cx| {
        r.play_in_pane(0, 0, cx);
        r.panes[0].play_pause();
    });
    assert!(h.wait_frame(0));
    // The file on disk is another one now (another size).
    h.update(|r, cx| {
        r.replace_library(
            |lib| {
                let mut items = lib.entries.to_vec();
                items[0].size += 1;
                lib.set_index(crate::library::Index::build(&lib.sources, items));
            },
            cx,
        );
        assert!(r.panes[0].video.is_some(), "the old one plays on");
        r.lib.heat.clear();
        r.panes[0].play_pause();
    });
    // The clip lasts a second: what is played of it counts toward a watch
    // profile, which is the one record a clip this short gets.
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.read(|r| r.panes[0].time.0 < 0.5 && r.panes[0].video.is_some()) && Instant::now() < deadline {
        h.update(|r, cx| r.tick(cx));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(h.read(|r| r.panes[0].time.0 > 0.0), "it played");
    let id = h.read(|r| r.lib.entries[0].id);
    assert!(h.read(|r| !r.lib.heat.contains_key(&id)), "nothing recorded for the new file");
    // Nor where it stopped, as the player is left with the old one on.
    h.update(|r, _| {
        r.lib.watch.remove(&id);
        r.note_video_places();
    });
    assert!(h.read(|r| !r.lib.watch.contains_key(&id)), "no place recorded for the new file");
}

/// A tag put on a folder from outside, as Finder does, shows without
/// rosier coming to the front again.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_tag_set_outside_rosier_shows_on_the_folder(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color, change};
    let mut h = Harness::open(cx, true);
    let (src, db) = h.read(|r| (r.lib.sources[0].path.clone(), r.db_path.clone()));
    // Only changes after every folder is registered are reported.
    let ready = h.read(|r| r.watch.as_ref().map(crate::watch::Watch::ready)).expect("the sources are watched");
    assert!(ready.recv_blocking().is_err());
    change(&db, &src, Change::Put(Color::Green))().unwrap();
    assert!(h.wait_for(|r| (r.lib.colors_of(&src) == [Color::Green]).then_some(())).is_some());
}

/// A right-click on the sidebar folder opens its menu, and the pointer on
/// "Color ▸" shows its colors.
fn open_color_menu(h: &mut Harness) {
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let row = crate::ui::drawn_bounds("side-src-0").expect("the folder's row").center();
    h.cx.simulate_mouse_down(row, gpui::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(row, gpui::MouseButton::Right, Modifiers::none());
    h.settle();
    let menu = |h: &mut Harness| h.read(|r| r.folder_menu.clone()).map(|menu| (menu.dir, menu.top, menu.colors));
    assert_eq!(menu(h), Some((src.clone(), true, false)));
    let color = crate::ui::drawn_bounds("folder-menu-color").expect("the Color row").center();
    h.cx.simulate_mouse_move(color, None, Modifiers::none());
    h.settle();
    assert_eq!(menu(h), Some((src, true, true)));
    let color = crate::ui::drawn_bounds("folder-menu-color").expect("the Color row");
    let first = crate::ui::drawn_bounds("color-menu-0").expect("the first color");
    assert!(first.left() >= color.right(), "{first:?} is right of {color:?}");
}

/// A color picked in a folder's menu goes on the folder, and picked again
/// comes off; "Remove all" takes the rest. The shortcut sheet closes the
/// menu.
#[gpui::test]
fn a_color_picked_in_the_menu_shows_on_the_folder(cx: &mut TestAppContext) {
    use crate::folder_colors::Color;
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let shown = h.read(|r| r.scope.clone());
    let pick = |h: &mut Harness, row: usize, colors: &[Color]| {
        open_color_menu(h);
        let at = crate::ui::drawn_bounds(&format!("color-menu-{row}")).expect("the menu's row").center();
        h.cx.simulate_click(at, Modifiers::none());
        h.settle();
        assert!(!h.read(|r| r.menu_open()));
        assert_eq!(h.read(|r| r.scope.clone()), shown, "the click was the menu's, not the folder's");
        assert!(h.wait_for(|r| (r.lib.colors_of(&src) == colors).then_some(())).is_some(), "row {row}: {colors:?}");
    };
    let (red, orange, gray) = (0, 1, 6);
    pick(&mut h, red, &[Color::Red]);
    pick(&mut h, gray, &[Color::Red, Color::Gray]);
    pick(&mut h, orange, &[Color::Red, Color::Gray, Color::Orange]);
    pick(&mut h, gray, &[Color::Red, Color::Orange]);
    pick(&mut h, crate::app::FolderMenu::REMOVE_ALL, &[]);
    open_color_menu(&mut h);
    h.keys("?");
    assert!(h.read(|r| r.show_help && r.folder_menu.is_none()));
}

/// C opens the colors menu of the folder the sidebar's keys are on, below
/// its row. Up and Down move through the menu, Enter picks, and Esc closes
/// only the menu.
#[gpui::test]
fn the_keys_open_and_move_through_the_colors_menu(cx: &mut TestAppContext) {
    use crate::app::FolderMenu;
    use crate::folder_colors::Color;
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let cursor = |h: &mut Harness| h.read(|r| r.folder_menu.as_ref().map(|menu| menu.cursor));
    h.keys("tab c");
    assert_eq!(cursor(&mut h), None, "a list has no colors");
    for _ in 0..10 {
        if h.read(|r| r.side_cursor == Some(Scope::Folder(src.clone()))) {
            break;
        }
        h.keys("down");
    }
    h.keys("c");
    assert_eq!(
        h.read(|r| r.folder_menu.clone()),
        Some(FolderMenu { dir: src.clone(), at: None, top: false, colors: true, cursor: Some(0) })
    );
    let row = crate::ui::drawn_bounds("side-src-0").expect("the folder's row");
    let first = crate::ui::drawn_bounds("color-menu-0").expect("the menu's first row");
    assert!(first.top() >= row.bottom() && first.left() > row.left(), "{first:?} is below {row:?}");

    h.keys("up");
    assert_eq!(cursor(&mut h), Some(Some(0)), "Up stops at the first row");
    h.keys("down down");
    assert_eq!(cursor(&mut h), Some(Some(2)));
    h.keys("enter");
    assert_eq!(cursor(&mut h), None, "Enter closed the menu");
    assert!(h.wait_for(|r| (r.lib.colors_of(&src) == [Color::Yellow]).then_some(())).is_some());

    h.keys("c escape");
    assert_eq!(cursor(&mut h), None);
    assert_eq!(h.read(|r| (r.screen, r.side_cursor.clone())), (Screen::Browse, Some(Scope::Folder(src.clone()))));
    h.keys("c down down down down down down down down down");
    assert_eq!(cursor(&mut h), Some(Some(FolderMenu::REMOVE_ALL)), "Down stops at the last row");
    h.keys("enter");
    assert!(h.wait_for(|r| r.lib.colors_of(&src).is_empty().then_some(())).is_some());
}

/// Changes asked for one after another are made in that order.
#[gpui::test]
fn color_changes_are_made_in_the_order_asked(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color};
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    h.update(|r, cx| {
        for change in [Change::Put(Color::Red), Change::Put(Color::Blue), Change::Take(Color::Red)] {
            r.change_folder_colors(src.clone(), change, cx);
        }
    });
    assert!(h.wait_for(|r| (r.lib.colors_of(&src) == [Color::Blue]).then_some(())).is_some());
    h.update(|r, cx| {
        for change in [Change::TakeAll, Change::Put(Color::Gray), Change::Put(Color::Green)] {
            r.change_folder_colors(src.clone(), change, cx);
        }
    });
    assert!(h.wait_for(|r| (r.lib.colors_of(&src) == [Color::Gray, Color::Green]).then_some(())).is_some());
}

/// A color picked twice before the first pick is read back comes off
/// again, and rosier counts as busy until the folder is read back.
#[gpui::test]
fn a_color_picked_twice_quickly_ends_where_it_started(cx: &mut TestAppContext) {
    use crate::folder_colors::Color;
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    h.update(|r, cx| {
        for _ in 0..2 {
            r.open_color_menu(src.clone(), cx);
            r.pick_color_menu_row(0, cx);
        }
        assert!(r.colors_busy(), "busy until the folder is read back");
    });
    assert!(h.wait_for(|r| (!r.colors_busy()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.lib.colors_of(&src).to_vec()), Vec::<Color>::new());
}

/// side_lists_folder says yes to the folders of the sidebar's rows, and no
/// to a folder in a closed one.
#[gpui::test]
fn the_sidebar_lists_the_folders_of_its_rows(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    picture(&src.join("outer/inner/p.jpg"), 32, 32, 1);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.settle();
    let (src, outer, inner) = h.read(|r| {
        let src = r.lib.sources[0].path.clone();
        (src.clone(), src.join("outer"), src.join("outer/inner"))
    });
    let rows = |h: &mut Harness| {
        h.read(|r| {
            r.side_rows()
                .into_iter()
                .filter_map(|row| match row.scope {
                    Scope::Folder(dir) => Some(dir),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    for folder in rows(&mut h) {
        assert!(h.read(|r| r.side_lists_folder(&folder)), "{}", folder.display());
    }
    assert!(h.read(|r| r.side_lists_folder(&src)));
    let listed = rows(&mut h);
    assert_eq!(h.read(|r| r.side_lists_folder(&inner)), listed.contains(&inner));
    assert_eq!(h.read(|r| r.side_lists_folder(&outer)), listed.contains(&outer));
    assert!(!h.read(|r| r.side_lists_folder(&src.join("nowhere"))));
}

/// A folder that comes into the library later shows the colors it has.
#[gpui::test]
fn a_folder_new_to_the_library_shows_its_colors(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color, change};
    let mut h = Harness::open(cx, true);
    let (src, db) = h.read(|r| (r.lib.sources[0].path.clone(), r.db_path.clone()));
    let later = src.join("later");
    picture(&later.join("p.jpg"), 32, 32, 1);
    change(&db, &later, Change::Put(Color::Purple))().unwrap();
    h.update(|r, cx| r.rescan(cx));
    assert!(h.wait_for(|r| (r.lib.colors_of(&later) == [Color::Purple]).then_some(())).is_some());
}

/// In a sidebar scrolled down, the menu C opens still hangs below the row
/// of its folder.
#[gpui::test]
fn the_colors_menu_follows_its_folder_in_a_scrolled_sidebar(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    for n in 0..60u8 {
        picture(&src.join(format!("zz_{n:02}/p.jpg")), 32, 32, n);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("tab end up up up up up up up up up up up up");
    h.settle();
    assert!(h.read(|r| r.sidebar_scroll.offset().y) < px(0.0), "the sidebar is scrolled");
    let (folder, at) = h.read(|r| {
        let Some(Scope::Folder(folder)) = r.side_cursor.clone() else { panic!("the keys are on a folder") };
        let at = r.lib.side_folders[0].iter().position(|f| f.path == folder).expect("a folder of the library");
        (folder, at)
    });
    h.keys("c");
    assert_eq!(h.read(|r| r.folder_menu.clone()).map(|menu| menu.dir), Some(folder));
    let row = crate::ui::drawn_bounds(&format!("side-f-0-{at}")).expect("the folder's row");
    let first = crate::ui::drawn_bounds("color-menu-0").expect("the menu's first row");
    assert!(first.top() >= row.bottom() && first.top() - row.bottom() < px(16.0), "{first:?} hangs below {row:?}");
}

/// The folder menu's first row opens the folder in the file manager, by
/// click or with the keys.
#[gpui::test]
fn the_folder_menu_opens_the_folder_in_the_file_manager(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let right_click = |h: &mut Harness| {
        let row = crate::ui::drawn_bounds("side-src-0").expect("the folder's row").center();
        h.cx.simulate_mouse_down(row, gpui::MouseButton::Right, Modifiers::none());
        h.cx.simulate_mouse_up(row, gpui::MouseButton::Right, Modifiers::none());
        h.settle();
    };
    right_click(&mut h);
    let open = crate::ui::drawn_bounds("folder-menu-open").expect("the Open row").center();
    h.cx.simulate_click(open, Modifiers::none());
    h.settle();
    assert_eq!(h.cx.opened_path(), Some(src.clone()));
    assert!(h.read(|r| r.folder_menu.is_none()));

    // Down, Down and Right go into the colors, Left back out, Up and Enter
    // open the folder.
    right_click(&mut h);
    h.keys("down down right");
    let menu = |h: &mut Harness| h.read(|r| r.folder_menu.as_ref().map(|m| (m.colors, m.cursor)));
    assert_eq!(menu(&mut h), Some((true, Some(0))));
    h.keys("left");
    assert_eq!(menu(&mut h), Some((false, Some(crate::app::FolderMenu::COLOR))));
    h.keys("up enter");
    assert!(h.read(|r| r.folder_menu.is_none()));
    assert_eq!(h.cx.opened_path(), Some(src));
}

/// A library folder closes and opens like the folders in it, by its arrow
/// or with Left and Right while the sidebar has the keys. Showing a folder
/// inside it opens it again.
#[gpui::test]
fn a_library_folder_closes_and_opens(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    picture(&src.join("a/p.jpg"), 32, 32, 1);
    picture(&src.join("b/p.jpg"), 32, 32, 2);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    // As rosier has it (macOS puts /private before /var, Windows may spell
    // a folder longer).
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let folders = |h: &mut Harness| h.read(|r| r.side_rows().iter().filter(|row| row.depth > 0).count());
    let all = folders(&mut h);
    assert!(all >= 2);
    let arrow = crate::ui::drawn_bounds("side-src-open-0").expect("the library folder's arrow").center();
    h.cx.simulate_click(arrow, Modifiers::none());
    h.settle();
    assert_eq!(folders(&mut h), 0, "closed");
    assert_eq!(h.read(|r| r.scope.clone()), Scope::All, "the arrow does not show the folder");
    let arrow = crate::ui::drawn_bounds("side-src-open-0").expect("the arrow stays while closed").center();
    h.cx.simulate_click(arrow, Modifiers::none());
    h.settle();
    assert_eq!(folders(&mut h), all, "open again");

    h.keys("tab");
    for _ in 0..10 {
        if h.read(|r| r.side_cursor == Some(Scope::Folder(src.join("a")))) {
            break;
        }
        h.keys("down");
    }
    h.keys("left");
    assert_eq!(h.read(|r| r.side_cursor.clone()), Some(Scope::Folder(src.clone())), "Left goes up to it");
    assert_eq!(folders(&mut h), all);
    h.keys("left");
    assert_eq!(folders(&mut h), 0, "Left closes it");
    h.keys("right");
    assert_eq!(folders(&mut h), all, "Right opens it");

    h.keys("left");
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("b")), cx));
    h.settle();
    assert_eq!(folders(&mut h), all, "showing a folder in it opens it");
}

/// A folder that cannot be written keeps its colors, and the status bar
/// says they were not saved.
#[cfg(target_os = "macos")]
#[gpui::test]
fn colors_that_cannot_be_saved_are_said_so(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;

    use crate::folder_colors::{Change, Color};
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    h.update(|r, cx| r.change_folder_colors(src.clone(), Change::Put(Color::Red), cx));
    assert!(h.wait_for(|r| (r.lib.colors_of(&src) == [Color::Red]).then_some(())).is_some());
    std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o555)).unwrap();
    h.update(|r, cx| r.change_folder_colors(src.clone(), Change::Put(Color::Blue), cx));
    let name = src.file_name().unwrap().to_string_lossy().into_owned();
    let said = crate::i18n::tf("status.colors_error", &[("name", name)]);
    assert!(h.wait_for(|r| (r.sync_note.as_ref() == Some(&said)).then_some(())).is_some());
    std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(h.read(|r| r.lib.colors_of(&src).to_vec()), [Color::Red]);
}

/// The title bar names the file in the chosen pane, and so does the window
/// for the system, but not in private mode.
#[gpui::test]
fn the_window_is_named_after_the_file_shown(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let named = |h: &mut Harness| (h.read(|r| r.title().map(|(name, _)| name)), h.read(|r| r.window_name.clone()));
    assert_eq!(named(&mut h), (None, "Rosier".into()), "the library");
    open_named(&mut h, "img_0.jpg");
    h.keys("2");
    open_named(&mut h, "img_1.jpg");
    let (title, window) = named(&mut h);
    assert_eq!(title.as_deref(), Some("img_1.jpg"));
    assert!(window.starts_with("img_1.jpg — ") && window.ends_with(" — Rosier"), "{window}");
    h.update(|r, cx| {
        r.set_focus(0);
        cx.notify();
    });
    h.settle();
    assert_eq!(named(&mut h).0.as_deref(), Some("img_0.jpg"), "the pane chosen");
    h.keys("ctrl-shift-n");
    assert_eq!(named(&mut h), (Some("img_0.jpg".into()), "Rosier".into()), "private");
    h.keys("escape");
    assert_eq!(named(&mut h), (None, "Rosier".into()));
}
