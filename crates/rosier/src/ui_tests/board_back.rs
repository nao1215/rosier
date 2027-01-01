//! The board and the library in turns: what the one was left with as the other was used.

use super::board::{Open, close, docked, middle, open, pictures_shown};
use super::*;
use crate::board::Source;

/// Files sent to the board are no longer the start of the next choice with Shift.
#[gpui::test]
fn shift_starts_anew_after_tiles_went_to_the_board(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let tiles = pictures_shown(&mut h);
    let at = |i: usize| middle(&format!("tile-{i}"));
    h.cx.simulate_click(at(tiles[1].row()), shortcut_mods());
    h.cx.simulate_click(at(tiles[2].row()), shortcut_mods());
    h.settle();
    h.keys("shift-g");
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 2).then_some(())).is_some());
    h.update(|r, _| r.browser.select(tiles[0]));
    h.cx.simulate_click(at(tiles[1].row()), Modifiers::shift());
    h.settle();
    let picked = |r: &Rosier, i: EntryIx| r.browser.picks().files.contains(r.base.lib.path(i).unwrap());
    assert_eq!(h.read(|r| tiles[..3].iter().map(|&i| picked(r, i)).collect::<Vec<_>>()), [true, true, false]);
}

/// A note written on a picture smaller than itself is on it.
#[gpui::test]
fn a_note_is_on_a_small_picture(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["pngs/shot_0.png"]);
    b.h.update(|r, cx| {
        r.boards.change(
            &mut r.base.ingest,
            &r.base.record,
            |b| {
                let i = b.board().items()[0].clone();
                let to = (i.x + 24.0, i.y + 24.0);
                b.board_mut().drag_began();
                b.board_mut().size_to(1, crate::board::Corner { right: true, bottom: true }, to);
                b.board_mut().drag_ended()
            },
            cx,
        );
    });
    b.keys("n");
    b.board.simulate_input("small");
    b.keys("escape");
    let items = b.items();
    assert!(items[0].w < 60.0, "{:?}", items[0]);
    assert_eq!(items[1].on, Some(1));
}

fn comic_on_board(b: &mut Open, name: &str, sizes: &[(u32, u32)], manga: Option<&str>) {
    let path = b.h.read(|r| r.base.lib.sources()[0].path.join(name));
    let mut files: Vec<(String, Vec<u8>)> =
        sizes.iter().enumerate().map(|(k, &(w, t))| (format!("{k:02}.png"), png(w, t, 90))).collect();
    if let Some(manga) = manga {
        let says = format!("<ComicInfo><Manga>{manga}</Manga></ComicInfo>");
        files.push(("ComicInfo.xml".into(), says.into_bytes()));
    }
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    rosier_media::book::tests::zip_of(&path, &files);
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).is_some());
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path, page: Some(0) }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| r.boards.board_book(&r.base.lib, &r.base.settings, 1)).is_some());
    b.settle();
}

/// The pages of a comic turn on the board in the direction the comic says it is read in.
#[gpui::test]
fn a_comic_on_the_board_is_read_as_it_says(cx: &mut TestAppContext) {
    for (manga, rtl) in [("YesAndRightToLeft", true), ("No", false)] {
        let mut b = open(cx);
        b.h.update(|r, _| r.base.settings.first_book.rtl = !rtl);
        comic_on_board(&mut b, "says.cbz", &[(40, 60); 3], Some(manga));
        let (.., now) = b.h.read(|r| r.boards.board_book(&r.base.lib, &r.base.settings, 1).unwrap());
        assert_eq!(now, rtl, "{manga}");
        // The next page is not read yet.
        let now = b.h.update(|r, cx| {
            r.boards.turn_page(&r.base.lib, &r.base.settings, &mut r.base.ingest, &r.base.record, 1, true, cx);
            r.boards.read_board_pictures(&r.base.lib, &r.base.ingest, (800.0, 600.0), 1.0, cx);
            r.boards.board_book(&r.base.lib, &r.base.settings, 1).unwrap().2
        });
        assert_eq!(now, rtl, "{manga}, as its page turns");
    }
}

/// A note on a page stays on the same part of the picture as a page of another shape comes.
#[gpui::test]
fn a_note_stays_on_a_page_of_another_shape(cx: &mut TestAppContext) {
    let mut b = open(cx);
    comic_on_board(&mut b, "shapes.cbz", &[(240, 60), (60, 240)], None);
    let i = b.items()[0].clone();
    b.h.update(|r, cx| {
        let at = (i.x + i.w * 0.1 - 10.0, i.y + i.h * 0.5 - 5.0, 20.0, 10.0);
        r.boards.change(&mut r.base.ingest, &r.base.record, |b| b.board_mut().add_note("here", at, 0).is_some(), cx);
    });
    assert_eq!(b.items()[1].on, Some(1));
    b.h.update(|r, cx| {
        r.boards.turn_page(&r.base.lib, &r.base.settings, &mut r.base.ingest, &r.base.record, 1, true, cx);
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items()[0].h > r.boards.board().items()[0].w).then_some(())).is_some());
    let (i, n) = (b.items()[0].clone(), b.items()[1].clone());
    let part = (n.x + n.w / 2.0 - i.x) / i.w;
    assert!((part - 0.1).abs() < 0.01, "{part} of {i:?}: {n:?}");
    assert!(close(n.y + n.h / 2.0, i.y + i.h / 2.0));
}

/// Show in library goes to a picture that is hidden there where it is listed.
#[gpui::test]
fn a_hidden_picture_of_the_board_is_shown_among_the_hidden(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_1.jpg"]);
    let path = b.h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    let i = b.h.read(|r| r.base.lib.find(&path).unwrap());
    b.h.update(|r, cx| r.marker().toggle_tile_hidden(i, cx));
    b.h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    b.h.update(|r, cx| r.set_scope(Scope::All, cx));
    b.h.update(|r, _| r.boards.pick(HashSet::from([1])));
    b.h.update(|r, cx| r.board_in_library(cx));
    assert_eq!(b.h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.selected())), (Scope::Hidden, Some(i)));
}

/// A hide undone while pictures of the board are compared puts the file back in the list the
/// panes had before, too.
#[gpui::test]
fn undoing_a_hide_reaches_the_panes_the_board_has(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let dir = b.h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let find = |b: &mut Open, n: &str| b.h.read(|r| r.base.lib.find(&dir.join(n)).unwrap());
    let (first, second) = (find(&mut b, "img_0.jpg"), find(&mut b, "img_1.jpg"));
    b.h.update(|r, cx| r.open(first, cx));
    let was = b.h.read(|r| r.viewer.panes[0].items.clone());
    b.h.keys("escape");
    b.put(&["trip/img_3.jpg", "trip/img_4.jpg"]);
    b.keys("ctrl-a p");
    assert!(b.h.wait_for(|r| (r.viewer.panes.len() == 2 && r.boards.lent_panes().is_some()).then_some(())).is_some());
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.screens().browse(Some(0), cx);
        r.open(second, cx);
    });
    assert!(b.h.wait_frame(0));
    b.h.update(|r, cx| r.marker().hide_shown(0, cx));
    b.h.update(|r, cx| r.marker().unhide_last(cx));
    b.h.update(|r, cx| r.back_from_board(cx));
    assert_eq!(b.h.read(|r| r.viewer.panes[0].items.clone()), was);
}

/// A new note is on the picture that was picked for it, also where another lies over it.
#[gpui::test]
fn a_note_is_on_the_picture_picked_for_it(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_1.jpg", "trip/img_2.jpg"]);
    b.h.update(|r, cx| {
        r.boards.change(
            &mut r.base.ingest,
            &r.base.record,
            |b| {
                let i = b.board().items()[0].clone();
                let over = b.board().items()[1].clone();
                let by = (i.x + i.w * 0.4 - over.x, i.y + i.h * 0.4 - over.y);
                b.board_mut().drag_began();
                b.board_mut().drag_to(&HashSet::from([2]), by);
                b.board_mut().drag_ended()
            },
            cx,
        );
        r.boards.pick(HashSet::from([1]));
    });
    b.settle();
    b.keys("n");
    b.board.simulate_input("mine");
    b.keys("escape");
    let note = b.items().into_iter().find(|i| i.source.is_none()).unwrap();
    assert_eq!(note.on, Some(1));
}

/// A hide is undone after the split went down to one of the compared pictures. The file goes
/// back to the pane from before, and not to the one that stood in its place for a while.
#[gpui::test]
fn undoing_a_hide_tells_the_lent_pane_from_the_one_in_its_place(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let dir = b.h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let find = |b: &mut Open, n: &str| b.h.read(|r| r.base.lib.find(&dir.join(n)).unwrap());
    let (first, second) = (find(&mut b, "img_0.jpg"), find(&mut b, "img_1.jpg"));
    b.h.update(|r, cx| r.open(first, cx));
    let was = b.h.read(|r| r.viewer.panes[0].items.clone());
    b.h.keys("escape");
    b.put(&["trip/img_3.jpg", "trip/img_4.jpg"]);
    b.keys("ctrl-a p");
    assert!(b.h.wait_for(|r| (r.viewer.panes.len() == 2 && r.boards.lent_panes().is_some()).then_some(())).is_some());
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.screens().browse(Some(0), cx);
        r.open(second, cx);
    });
    assert!(b.h.wait_frame(0));
    b.h.update(|r, cx| r.marker().hide_shown(0, cx));
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.set_split(1, cx);
    });
    b.h.update(|r, cx| r.marker().unhide_last(cx));
    b.h.update(|r, cx| r.back_from_board(cx));
    assert_eq!(b.h.read(|r| r.viewer.panes[0].items.clone()), was);
}

/// The same once the lent pane is back. It gets the files of both lists again, and stays on the
/// pages it went to with the first of them.
#[gpui::test]
fn undoing_a_hide_after_the_lent_pane_is_back_goes_list_by_list(cx: &mut TestAppContext) {
    let dir = TempDir::new("hide-lent");
    let src = dir.0.join("Pictures");
    for (k, name) in ["a.jpg", "b.jpg", "c.jpg", "d.jpg"].into_iter().enumerate() {
        picture(&src.join(name), 32, 32, k as u8);
    }
    std::fs::copy(src.join("c.jpg"), src.join("c.cr2")).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 5 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let mut b = super::board::open_of(h, cx);
    let names = |h: &mut Harness| -> (Vec<String>, String) {
        h.read(|r| {
            let name = |i: EntryIx| r.base.lib.entries()[i].path.file_name().unwrap().to_string_lossy().into_owned();
            let p = &r.viewer.panes[0];
            (p.items.iter().map(|&i| name(i)).collect(), p.current().map_or_default(name))
        })
    };
    // Four files from a file manager, with the RAW file by itself.
    let given = ["a.jpg", "c.cr2", "c.jpg", "d.jpg"].map(|name| root.join(name));
    b.h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &given, None, cx);
    });
    assert!(b.h.wait_for(|r| (r.viewer.panes[0].items.len() == 4).then_some(())).is_some());
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
    b.h.update(|r, cx| {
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
    assert!(b.h.wait_frame(0));
    // Two others are compared, and one of the panes goes to another list.
    b.put(&["a.jpg", "d.jpg"]);
    b.keys("ctrl-a p");
    assert!(b.h.wait_for(|r| (r.viewer.panes.len() == 2 && r.boards.lent_panes().is_some()).then_some(())).is_some());
    let jpeg = b.h.read(|r| r.base.lib.entries().named("c.jpg").unwrap());
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.screens().browse(Some(0), cx);
        r.open(jpeg, cx);
    });
    assert!(
        b.h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == jpeg))
            .is_some()
    );
    b.h.update(|r, cx| r.marker().hide_shown(0, cx));
    b.h.update(|r, cx| r.back_from_board(cx));
    b.h.update(|r, cx| r.marker().unhide_last(cx));
    let files = ["a.jpg", "c.cr2", "c.jpg", "d.jpg"].map(String::from).to_vec();
    assert_eq!(names(&mut b.h), (files, "a.jpg".to_string()));
}

/// A board deleted right after a file was hidden leaves the file to be brought back, and the board
/// can be brought back too. Neither takes the place of the other.
#[gpui::test]
fn a_board_deleted_after_hiding_a_file_leaves_both_to_undo(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let (was, id) = (b.items(), b.h.read(|r| r.boards.desk.id()));
    b.h.keys("enter");
    assert!(b.h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    let file = b.h.read(|r| r.viewer.panes[0].current().unwrap());
    b.h.keys("delete");
    assert!(b.h.read(|r| r.base.lib.is_hidden(file)));
    b.h.update(|r, cx| r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx));
    b.h.keys("secondary-z");
    assert!(!b.h.read(|r| r.base.lib.is_hidden(file)), "the file comes back");
    b.h.update(|r, cx| r.boards.bring_board_back(&mut r.base.ingest, &r.base.record, &mut r.base.undo, cx));
    b.settle();
    assert_eq!((b.h.read(|r| r.boards.desk.id()), b.items()), (id, was));
}
