//! What happens to an open library or viewer when files change on the disk.
//! `tests/fixtures/changes/` has one file for each state. ROSIER_WRITE_KEYS=1 writes them
//! again (see `key_table`).

use super::key_table::{compare, state};
use super::*;
use crate::book::Layout;
use crate::entries::nr;
use crate::library::Scope;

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
    let file = |i: EntryIx| image::open(&r.lib.entries[i].path).ok().map(|p| i32::from(p.to_rgb8().get_pixel(1, 1)[0]));
    let same = |what: &str, i: EntryIx, image: &gpui::RenderImage| {
        if r.lib.entries[i].path.extension().is_some_and(|e| e == "jpg")
            && let Some(want) = file(i)
        {
            let is = middle(image);
            assert!((is - want).abs() < 6, "{what} of {:?} is {is}, the file {want}", r.lib.entries[i].path);
        }
    };
    let ours = |i: &EntryIx| r.lib.entries[*i].path.file_stem().is_some_and(|s| s.len() <= 2);
    for i in r.lib.entries.numbers().filter(ours) {
        if let Some(image) = r.pictures.thumbs.get(i) {
            same("the tile", nr(i.row()), image);
        }
    }
    for p in r.viewer.panes.iter().filter(|p| p.book.is_none() && p.on_screen() && p.layout.is_none()) {
        if let (Some(i), Some(image)) = (p.shown.filter(&ours), &p.frame) {
            assert_eq!(p.current(), Some(i));
            same("the pane", nr(i.row()), image);
        }
    }
}

fn check(cx: &mut TestAppContext, table: &str, open: impl Fn(&mut Harness, &Path)) {
    let mut lines = String::new();
    for (what, change) in CHANGES {
        let dir = TempDir::new("changes");
        let src = library(&dir.0);
        let trip = src.join("set");
        NAMES.iter().for_each(|n| gray(&trip.join(format!("{n}.jpg")), gray_of(n)));
        let mut h = Harness::open_in(cx, dir, vec![src]);
        let trip = trip.canonicalize().unwrap();
        assert!(
            h.wait_for(|r| (!r.ingest.indexing && r.lib.find(&trip.join("f.jpg")).is_some()).then_some(())).is_some()
        );
        h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
        let c = h.read(|r| r.lib.find(&trip.join("c.jpg"))).unwrap();
        h.update(|r, _| r.select(c));
        open(&mut h, &trip);
        h.settle();
        h.read(is_of_its_file);
        let before = state(&mut h);
        h.update(|r, _| r.hold_rescans = true);
        change(&trip);
        h.update(|r, cx| {
            r.hold_rescans = false;
            r.rescan(cx);
        });
        assert!(h.wait_for(|r| (!r.ingest.indexing).then_some(())).is_some());
        // What the change has read again.
        assert!(
            h.wait_for(|r| r.viewer.panes.iter().all(|p| p.current().is_none() || p.on_screen()).then_some(()))
                .is_some()
        );
        h.settle();
        h.read(is_of_its_file);
        lines.push_str(&compare(&before, &state(&mut h)).map_or_else(String::new, |now| format!("{what} | {now}\n")));
        h.close();
    }
    super::key_table::keep(&format!("changes/{table}"), &lines);
}

fn play(h: &mut Harness, ix: usize, path: &Path) {
    let i = h.read(|r| r.lib.find(path)).unwrap();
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
        h.update(|r, _| r.browser.picks.files.extend(["a.jpg", "c.jpg", "d.jpg"].map(|n| dir.join(n))));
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
            r.toggle_info(cx);
            r.shell.pane_menu = Some((0, crate::app::PaneMenu::Fit));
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
            r.set_focus(0);
            r.set_split(1, cx);
        });
    });
}

#[gpui::test]
fn changes_under_a_spread_of_a_folder(cx: &mut TestAppContext) {
    check(cx, "spread", |h, dir| {
        play(h, 0, &dir.join("c.jpg"));
        let spread = Layout { spread: true, rtl: false, vertical: false, cover: false };
        h.update(|r, cx| r.set_layout(0, Some(spread), cx));
    });
}

#[gpui::test]
fn changes_after_a_hide(cx: &mut TestAppContext) {
    check(cx, "hidden", |h, dir| {
        play(h, 0, &dir.join("b.jpg"));
        h.update(|r, cx| r.hide_shown(0, cx));
        assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    });
}

#[gpui::test]
fn changes_under_a_board(cx: &mut TestAppContext) {
    check(cx, "board", |h, dir| {
        let all = ["a.jpg", "c.jpg"].map(|n| dir.join(n));
        h.update(|r, cx| r.drop_tiles(&all, None, cx));
        assert!(h.wait_for(|r| (r.boards.board.items().len() == 2).then_some(())).is_some());
    });
}
