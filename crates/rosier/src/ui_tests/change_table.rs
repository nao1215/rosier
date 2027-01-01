//! What happens to an open library or viewer when files change on the disk.
//! `tests/fixtures/changes/` has one file for each state. ROSIER_WRITE_KEYS=1 writes them
//! again (see `key_table`).

use std::collections::BTreeMap;

use super::key_table::{compare, state};
use super::*;
use crate::entries::nr;
use crate::library::{Dir, Scope, SortBy};
use rosier_media::book::Layout;

/// The files are a.jpg to f.jpg, each filled with its own gray.
const NAMES: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

fn gray_of(name: &str) -> u8 {
    20 + 35 * NAMES.iter().position(|n| *n == name).unwrap() as u8
}

fn gray(path: &Path, value: u8) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbImage::from_pixel(64, 48, image::Rgb([value; 3])).save(path).unwrap();
}

/// A change to the files. c.jpg is the one selected or on screen.
type Change = (&'static str, fn(&Path));
const CHANGES: &[Change] = &[
    ("nothing", |_| ()),
    ("one before renamed to the end", |d| std::fs::rename(d.join("a.jpg"), d.join("z.jpg")).unwrap()),
    ("the one on renamed to the end", |d| std::fs::rename(d.join("c.jpg"), d.join("z.jpg")).unwrap()),
    ("the one on renamed in case", |d| {
        std::fs::rename(d.join("c.jpg"), d.join("c.tmp")).unwrap();
        std::fs::rename(d.join("c.tmp"), d.join("C.jpg")).unwrap();
    }),
    ("one before deleted", |d| std::fs::remove_file(d.join("a.jpg")).unwrap()),
    ("the one on deleted", |d| std::fs::remove_file(d.join("c.jpg")).unwrap()),
    ("the one after deleted", |d| std::fs::remove_file(d.join("d.jpg")).unwrap()),
    ("the last ones deleted", |d| {
        ["c", "d", "e", "f"].iter().for_each(|n| std::fs::remove_file(d.join(format!("{n}.jpg"))).unwrap());
    }),
    ("one before written over", |d| gray(&d.join("a.jpg"), 250)),
    ("the one on written over", |d| gray(&d.join("c.jpg"), 250)),
    ("one new before all", |d| gray(&d.join("0.jpg"), 240)),
    ("one new after it", |d| gray(&d.join("c2.jpg"), 240)),
    ("the folder renamed", |d| std::fs::rename(d, d.with_file_name("other")).unwrap()),
    ("the folder deleted", |d| std::fs::remove_dir_all(d).unwrap()),
];

/// The gray in the middle of `image`.
fn middle(image: &gpui::RenderImage) -> i32 {
    let size = image.size(0);
    let at = (i32::from(size.width) * (i32::from(size.height) / 2) + i32::from(size.width) / 2) as usize * 4;
    i32::from(image.as_bytes(0).unwrap()[at])
}

/// Checks that every thumbnail and picture has the gray of the file it is kept for.
fn is_of_its_file(r: &Rosier) {
    let file =
        |i: EntryIx| image::open(&r.base.lib.entries()[i].path).ok().map(|p| i32::from(p.to_rgb8().get_pixel(1, 1)[0]));
    let same = |what: &str, i: EntryIx, image: &gpui::RenderImage| {
        if r.base.lib.entries()[i].path.extension().is_some_and(|e| e == "jpg")
            && let Some(want) = file(i)
        {
            let is = middle(image);
            assert!((is - want).abs() < 6, "{what} of {:?} is {is}, the file {want}", r.base.lib.entries()[i].path);
        }
    };
    let ours = |i: &EntryIx| r.base.lib.entries()[*i].path.file_stem().is_some_and(|s| s.len() <= 2);
    for i in r.base.lib.entries().numbers().filter(ours) {
        if let Some(image) = r.base.pictures.grid().get(i) {
            same("the tile", nr(i.row()), image);
        }
    }
    for p in r.viewer.panes.iter().filter(|p| p.reading.book.is_none() && p.on_screen() && p.reading.layout.is_none()) {
        if let (Some(i), Some(image)) = (p.screen.shown.filter(&ours), &p.screen.frame) {
            assert_eq!(p.current(), Some(i));
            same("the pane", nr(i.row()), image);
        }
    }
}

/// `state`, with the marks each file has.
fn state_and_marks(h: &mut Harness) -> BTreeMap<String, String> {
    let mut state = state(h);
    h.read(|r| {
        for i in r.base.lib.entries().numbers() {
            let (stars, favorite) = (r.base.lib.rating(i), r.base.lib.is_favorite(i));
            if stars > 0 || favorite {
                let name = r.base.lib.entries()[i].path.file_name().unwrap().to_string_lossy();
                state.insert(format!("marks of {name}"), format!("{stars} favorite {favorite}"));
            }
        }
    });
    state
}

/// Whether rosier runs when the files change.
#[derive(PartialEq)]
enum When {
    Running,
    Closed,
}

fn check(cx: &mut TestAppContext, table: &str, open: impl Fn(&mut Harness, &Path)) {
    check_when(cx, table, When::Running, open);
}

/// Opens rosier on files that changed while it was closed.
///
/// What it shows depends on what is known first. A pane whose file is gone moves on at once
/// unless the scan has found the file under its new name. Here it is always the same order,
/// with the files of the last session first, then the library and its scan, then the pictures.
fn open_after_a_change(cx: &mut TestAppContext, dir: TempDir) -> Harness {
    let (open_library, library) = async_channel::bounded::<()>(1);
    let (open_pictures, pictures) = async_channel::bounded::<()>(1);
    probe::close_gate_at_start("library", library);
    probe::close_gate_at_start("every picture", pictures);
    let mut h = Harness::begin_in(cx, dir, Vec::new());
    h.cx.run_until_parked();
    drop(open_library);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    probe::open_gates();
    drop(open_pictures);
    h
}

fn check_when(cx: &mut TestAppContext, table: &str, when: When, open: impl Fn(&mut Harness, &Path)) {
    let mut lines = String::new();
    for (what, change) in CHANGES {
        let dir = TempDir::new("changes");
        let src = library(&dir.0);
        let trip = src.join("set");
        for (days, name) in NAMES.iter().enumerate() {
            let file = trip.join(format!("{name}.jpg"));
            gray(&file, gray_of(name));
            let at = std::time::UNIX_EPOCH + Duration::new(86_400 * (10_000 + days as u64), 5_000 + days as u32);
            std::fs::File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
        }
        let mut h = Harness::open_in(cx, dir, vec![src]);
        let trip = trip.canonicalize().unwrap();
        assert!(
            h.wait_for(
                |r| (!r.base.ingest.is_reading() && r.base.lib.find(&trip.join("f.jpg")).is_some()).then_some(())
            )
            .is_some()
        );
        h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
        let c = h.read(|r| r.base.lib.find(&trip.join("c.jpg"))).unwrap();
        h.update(|r, _| r.browser.select(c));
        open(&mut h, &trip);
        h.settle();
        h.read(is_of_its_file);
        let before = state_and_marks(&mut h);
        if when == When::Closed {
            let dir = h.close();
            change(&trip);
            h = open_after_a_change(cx, dir);
        } else {
            probe::hold_rescans(true);
            change(&trip);
            h.update(|r, cx| {
                probe::hold_rescans(false);
                r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
            });
        }
        assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
        // What the change has read again. In the library the panes wait to be looked at.
        let is_read = |p: &crate::pane::Pane| p.current().is_none() || p.on_screen();
        let all_read = |r: &Rosier| !r.base.nav.in_player() || r.viewer.panes.iter().all(is_read);
        assert!(h.wait_for(|r| all_read(r).then_some(())).is_some());
        h.settle();
        h.read(is_of_its_file);
        lines.push_str(
            &compare(&before, &state_and_marks(&mut h)).map_or_else(String::new, |now| format!("{what} | {now}\n")),
        );
        h.close();
    }
    super::key_table::keep(&format!("changes/{table}"), &lines);
}

fn play(h: &mut Harness, ix: usize, path: &Path) {
    let i = h.read(|r| r.base.lib.find(path)).unwrap();
    h.update(|r, cx| r.play_in_pane(ix, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[ix].on_screen().then_some(())).is_some());
}

#[gpui::test]
fn changes_under_the_library(cx: &mut TestAppContext) {
    check(cx, "library", |_, _| ());
}

#[gpui::test]
fn changes_under_tiles_picked(cx: &mut TestAppContext) {
    check(cx, "picked", |h, dir| {
        h.update(|r, _| r.browser.picks_mut().files.extend(["a.jpg", "c.jpg", "d.jpg"].map(|n| dir.join(n))));
    });
}

#[gpui::test]
fn changes_under_the_tags_of_a_tile(cx: &mut TestAppContext) {
    check(cx, "tags", |h, _| h.keys("t"));
}

#[gpui::test]
fn changes_under_a_picture(cx: &mut TestAppContext) {
    check(cx, "picture", |h, _| {
        h.keys("enter");
        assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    });
}

#[gpui::test]
fn changes_under_a_picture_with_its_menu(cx: &mut TestAppContext) {
    check(cx, "menu", |h, dir| {
        play(h, 0, &dir.join("c.jpg"));
        h.update(|r, cx| {
            r.viewer.details.toggle_info(&r.viewer.panes, &r.base.lib, cx);
            r.viewer.controls.open_menu(0, crate::app::PaneMenu::Fit);
        });
    });
}

#[gpui::test]
fn changes_under_two_panes(cx: &mut TestAppContext) {
    check(cx, "two", |h, dir| {
        h.update(|r, cx| r.set_split(2, cx));
        play(h, 0, &dir.join("c.jpg"));
        play(h, 1, &dir.join("e.jpg"));
    });
}

#[gpui::test]
fn changes_under_a_pane_set_aside(cx: &mut TestAppContext) {
    check(cx, "aside", |h, dir| {
        h.update(|r, cx| r.set_split(2, cx));
        play(h, 1, &dir.join("c.jpg"));
        play(h, 0, &dir.join("a.jpg"));
        h.update(|r, cx| {
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
            r.set_split(1, cx);
        });
    });
}

#[gpui::test]
fn changes_under_a_spread_of_a_folder(cx: &mut TestAppContext) {
    check(cx, "spread", |h, dir| {
        play(h, 0, &dir.join("c.jpg"));
        let spread = Layout { spread: true, rtl: false, vertical: false, cover: false };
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
                .set_layout(Some(spread), cx);
        });
    });
}

#[gpui::test]
fn changes_after_a_hide(cx: &mut TestAppContext) {
    check(cx, "hidden", |h, dir| {
        play(h, 0, &dir.join("b.jpg"));
        h.update(|r, cx| r.marker().hide_shown(0, cx));
        assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    });
}

#[gpui::test]
fn changes_under_a_board(cx: &mut TestAppContext) {
    check(cx, "board", |h, dir| {
        let all = ["a.jpg", "c.jpg"].map(|n| dir.join(n));
        h.update(|r, cx| r.drop_tiles(On::test(), &all, None, cx));
        assert!(h.wait_for(|r| (r.boards.board().items().len() == 2).then_some(())).is_some());
    });
}

/// Gives stars and hearts to three of the files.
fn mark(h: &mut Harness, dir: &Path) {
    h.update(|r, cx| {
        let [a, c, d] = ["a.jpg", "c.jpg", "d.jpg"].map(|n| r.base.lib.find(&dir.join(n)).unwrap());
        r.browser.set_ratings(On::test(), &mut r.base, &[a, c], 2, cx);
        r.browser.set_rating(On::test(), &mut r.base, d, 5, cx);
        r.marker().set_favorites(On::test(), &[c, d], true, cx);
    });
}

#[gpui::test]
fn changes_under_marks(cx: &mut TestAppContext) {
    check(cx, "marks", mark);
}

#[gpui::test]
fn changes_under_the_favorites(cx: &mut TestAppContext) {
    check(cx, "favorites", |h, dir| {
        mark(h, dir);
        h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
        play(h, 0, &dir.join("c.jpg"));
    });
}

#[gpui::test]
fn changes_under_a_list_by_date(cx: &mut TestAppContext) {
    check(cx, "dates", |h, dir| {
        h.update(|r, cx| {
            r.browser.set_sort(SortBy::Date);
            r.browser.set_sort_dir(Some(Dir::Desc));
            r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
            cx.notify();
        });
        play(h, 0, &dir.join("c.jpg"));
    });
}

#[gpui::test]
fn changes_under_a_shuffle(cx: &mut TestAppContext) {
    check(cx, "shuffle", |h, dir| {
        play(h, 0, &dir.join("c.jpg"));
        let spread = Layout { spread: true, rtl: false, vertical: false, cover: false };
        h.update(|r, cx| {
            r.viewer.set_rng(crate::queue::Rng::of(7));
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
                .set_layout(Some(spread), cx);
            while r.viewer.panes[0].order != crate::prefs::PlayOrder::Shuffle {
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
                        0,
                    )
                    .cycle_play_order(cx);
            }
        });
    });
}

#[gpui::test]
fn changes_under_a_raw_file_with_its_jpeg(cx: &mut TestAppContext) {
    check(cx, "raw", |h, dir| {
        for raw in ["a.cr2", "c.cr2", "c.dng"] {
            std::fs::copy(dir.join(raw).with_extension("jpg"), dir.join(raw)).unwrap();
        }
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        assert!(
            h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries().named("c.dng").is_some()).then_some(()))
                .is_some()
        );
        mark(h, dir);
        play(h, 0, &dir.join("c.jpg"));
    });
}

#[gpui::test]
fn changes_in_private_mode(cx: &mut TestAppContext) {
    check(cx, "private", |h, dir| {
        h.update(|r, cx| r.toggle_private(cx));
        play(h, 0, &dir.join("c.jpg"));
    });
}

#[gpui::test]
fn changes_while_closed(cx: &mut TestAppContext) {
    check_when(cx, "closed", When::Closed, |h, dir| {
        mark(h, dir);
        h.update(|r, cx| r.set_split(2, cx));
        play(h, 0, &dir.join("c.jpg"));
        play(h, 1, &dir.join("e.jpg"));
    });
}
