//! Going from one screen to the other: each way leaves the player as Esc does.

use super::*;

/// Opens a book of 12 pages in pane 0 and waits for the filmstrip's pictures of its first pages.
fn book_with_its_strip(h: &mut Harness) -> rosier_media::media::Entry {
    let pages: Vec<(String, Vec<u8>)> = (0..12u8).map(|k| (format!("{k:03}.png"), png(60, 90, k * 5))).collect();
    let files: Vec<(&str, &[u8])> = pages.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    book_strip::open_archive(h, "vol.cbz", None, |path| rosier_media::book::tests::zip_of(path, &files));
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(top + y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    let made = |r: &Rosier| {
        let b = &r.viewer.panes[0].reading.book.as_ref()?.entry;
        let book = &r.base.lib.entries()[*b];
        r.base.pictures.page_thumbs().get(book, "000.png").map(|_| book.clone())
    };
    h.wait_for(made).expect("the strip has its pictures")
}

fn left_as_esc_leaves(h: &mut Harness, book: &rosier_media::media::Entry) {
    let strip = |r: &Rosier| r.base.pictures.page_thumbs().get(book, "000.png").is_some();
    assert!(h.read(|r| !r.base.nav.in_player()));
    assert!(!h.read(strip), "the pictures of the strip are let go of");
    // A folder dropped shows alone, without the book.
    if let Some(tile) = h.read(|r| r.base.lib.find(&book.path).and_then(|i| r.browser.tiles.listed_tile_of(i))) {
        assert_eq!(h.read(|r| r.browser.tiles.selected()), Some(tile), "the grid has the book the viewer showed");
    }
}

#[gpui::test]
fn esc_leaves_the_player_for_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let book = book_with_its_strip(&mut h);
    h.keys("escape");
    left_as_esc_leaves(&mut h, &book);
}

#[gpui::test]
fn a_folder_dropped_on_the_player_leaves_it_as_esc_does(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let book = book_with_its_strip(&mut h);
    let other = h._dir.0.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("a.png"), png(40, 40, 9)).unwrap();
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    board_collect::drop_in(&mut h.cx, &[other], point(px(x0 + w / 2.0), px(y0 + ph / 2.0)));
    h.settle();
    assert!(h.wait_for(|r| (!r.base.nav.in_player()).then_some(())).is_some());
    left_as_esc_leaves(&mut h, &book);
}
