//! The filmstrip over a book, which shows its pages.

use super::*;
use crate::entries::nr;
use crate::ui::drawn_bounds;
use rosier_media::book::Layout;

/// Opens a book of `n` pages, each a shade of its own, read as `layout`.
fn open_book(h: &mut Harness, n: u8, layout: Layout) {
    let pages: Vec<(String, Vec<u8>)> = (0..n).map(|k| (format!("{k:03}.png"), png(60, 90, k * 5))).collect();
    let files: Vec<(&str, &[u8])> = pages.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    open_archive(h, "vol.cbz", Some(layout), |path| rosier_media::book::tests::zip_of(path, &files));
}

/// Opens the archive `write` makes, in `layout` if one was chosen for it.
pub(super) fn open_archive(h: &mut Harness, name: &str, layout: Option<Layout>, write: impl Fn(&std::path::Path)) {
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir.join(name));
    let path = dir.join(name).canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| {
        r.base.lib.layouts_mut().extend(layout.map(|l| (path.clone(), l)));
        r.play_in_pane(0, i, cx);
    });
    assert!(h.wait_frame(0));
    let read_in = h
        .wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(r.viewer.panes[0].reading.layout).flatten())
        .unwrap();
    assert!(layout.is_none_or(|l| l == read_in));
}

const LTR: Layout = Layout { spread: true, rtl: false, vertical: false, cover: true };
const RTL: Layout = Layout { rtl: true, ..LTR };

/// Has the pointer rest over the pane, away from the bars, so they show.
fn show_bars(h: &mut Harness) {
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(top + y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
}

fn middle(h: &mut Harness, page: usize) -> Option<gpui::Point<gpui::Pixels>> {
    h.settle();
    drawn_bounds(&format!("strip-page-{page}")).map(|b| b.center())
}

/// Moves onto the picture of `page` in the strip and clicks it. The strip
/// draws apart under the pointer, so it goes there twice.
fn click_page(h: &mut Harness, page: usize) {
    for _ in 0..3 {
        let at = middle(h, page).expect("in the strip");
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        h.settle();
    }
    let at = middle(h, page).unwrap();
    h.cx.simulate_click(at, Modifiers::none());
    assert!(h.wait_frame(0));
}

#[gpui::test]
fn a_page_picked_in_the_filmstrip_opens_with_its_pair(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_book(&mut h, 12, LTR);
    assert!(!h.read(|r| r.base.pictures.page_thumbs().busy()), "none made before the strip shows");
    show_bars(&mut h);
    let name = |k: usize| format!("{k:03}.png");
    let made = |r: &Rosier, k: usize| {
        let b = &r.viewer.panes[0].reading.book.as_ref().unwrap().entry;
        r.base.pictures.page_thumbs().get(&r.base.lib.entries()[*b], &name(k)).is_some()
    };
    assert!(h.wait_for(|r| (0..8).all(|k| made(r, k)).then_some(())).is_some(), "the pages have their pictures");
    let (left, right) = (middle(&mut h, 2).unwrap(), middle(&mut h, 5).unwrap());
    assert!(left.x < right.x, "read left to right");
    // 0 | 1-2 | 3-4 | 5-6: the second page of a pair opens the pair.
    click_page(&mut h, 6);
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 5);
    assert_eq!(h.read(|r| r.viewer.reel(&r.base.lib, 0).map(|reel| reel.at)), Some(5));
    assert!(drawn_bounds("strip-number").is_some(), "the page under the pointer says its number");
    // The library lets the pictures go.
    h.update(|r, cx| r.screens().browse(None, cx));
    h.settle();
    assert!(!h.read(|r| made(r, 5)));
}

#[gpui::test]
fn a_book_read_right_to_left_has_its_filmstrip_so_too(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_book(&mut h, 12, RTL);
    show_bars(&mut h);
    let (first, later) = (middle(&mut h, 0).unwrap(), middle(&mut h, 4).unwrap());
    assert!(later.x < first.x, "the next pages to the left");
    click_page(&mut h, 3);
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 3);
}

/// Scrolled vertically, a book read right to left still has page 1 first.
#[gpui::test]
fn a_page_picked_goes_there_in_vertical_scroll(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_book(&mut h, 12, Layout { spread: false, vertical: true, ..RTL });
    show_bars(&mut h);
    assert!(middle(&mut h, 0).unwrap().x < middle(&mut h, 4).unwrap().x);
    click_page(&mut h, 5);
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 5);
}

/// The strip slides over this book only, and stops at its last page.
#[gpui::test]
fn the_filmstrip_of_a_book_stops_at_its_ends(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_book(&mut h, 40, LTR);
    show_bars(&mut h);
    let at = middle(&mut h, 7).unwrap();
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    h.update(|r, cx| {
        r.viewer.strip_mut().shift = (0, 0, 1000.0);
        cx.notify();
    });
    h.settle();
    assert!(drawn_bounds("strip-page-39").is_some(), "the last page is in the strip");
    let held = h.read(|r| r.base.pictures.page_thumbs().shown_count());
    assert!(held <= 17, "{held} pages held as on screen");
}

/// The strip leaves out the pictures of a 7z too large to keep unpacked, as
/// every page of it is unpacked from its start. It still goes to its pages.
#[gpui::test]
fn a_huge_7z_has_numbers_without_pictures(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let page = |c: u8| {
        let mut bmp = std::io::Cursor::new(Vec::new());
        let shade = image::RgbImage::from_pixel(1000, 1000, image::Rgb([c; 3]));
        shade.write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        bmp.into_inner()
    };
    let pages: Vec<(String, Vec<u8>)> = (0..6).map(|k| (format!("{k:03}.bmp"), page(k * 30))).collect();
    let single = Layout { spread: false, ..LTR };
    let huge = |path: &std::path::Path| {
        let mut w = sevenz_rust2::ArchiveWriter::create(path).unwrap();
        let entries = pages.iter().map(|(n, _)| sevenz_rust2::ArchiveEntry::new_file(n)).collect();
        let readers = pages.iter().map(|(_, d)| sevenz_rust2::SourceReader::new(d.as_slice())).collect();
        w.push_archive_entries(entries, readers).unwrap();
        w.finish().unwrap();
    };
    // The same in a book of two volumes, beside one that reads page by page.
    let dir = h._dir.0.clone();
    huge(&dir.join("inner.cb7"));
    rosier_media::book::tests::zip_of(&dir.join("small.cbz"), &[("1.png", &png(6, 9, 1))]);
    let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
    let both = dir.join("both.cbz");
    rosier_media::book::tests::zip_of(&both, &[("a.cb7", &read("inner.cb7")), ("b.cbz", &read("small.cbz"))]);
    assert!(rosier_media::book::starts_over(&both, "a.cb7/000.bmp"));
    assert!(!rosier_media::book::starts_over(&both, "b.cbz/1.png"));
    open_archive(&mut h, "huge.cb7", Some(single), huge);
    show_bars(&mut h);
    assert!(h.wait_for(|r| (!r.base.pictures.page_thumbs().busy()).then_some(())).is_some());
    let any = h.read(|r| {
        let book = r.viewer.panes[0].reading.book.as_ref().unwrap();
        let (b, pages) = (&book.entry, book.pages());
        pages.iter().any(|p| r.base.pictures.page_thumbs().get(&r.base.lib.entries()[*b], p).is_some())
    });
    assert!(!any, "none was unpacked for the strip");
    click_page(&mut h, 4);
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 4);
}

/// End goes to the bottom of a last page far taller than the others, which is
/// read only once it is on screen. Scrolled since, the column stays there.
#[gpui::test]
fn end_reaches_the_bottom_of_a_tall_last_page(cx: &mut TestAppContext) {
    for scrolled in [false, true] {
        let mut h = Harness::open(cx, true);
        let path = h._dir.0.join("Pictures/long.cbz");
        comic(&path, (0..9).map(|k| png(60, if k == 8 { 600 } else { 90 }, k * 20)));
        let path = path.canonicalize().unwrap();
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(h.wait_frame(0));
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
                .set_layout(Some(COLUMN), cx);
        });
        assert!(h.wait_for(|r| r.viewer.panes.in_column(&r.base.lib, 0).then_some(())).is_some());
        assert!(
            h.read(|r| r.viewer.panes[0].reading.column.aspects.keys().all(|p| !p.ends_with("09.png"))),
            "not read yet"
        );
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
                    0,
                )
                .go_to_end(true, cx);
            if scrolled {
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
                        0,
                    )
                    .scroll(-40.0, cx);
            }
        });
        let read = |r: &Rosier| r.viewer.panes[0].reading.column.aspects.values().any(|&a| a > 9.0).then_some(());
        assert!(h.wait_for(read).is_some(), "the last page is read");
        assert_eq!(h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.column().at_end())), !scrolled);
    }
}

/// A slideshow in vertical scroll glides in picture in picture too, with the
/// library in the main window. A beat that scrolls within a tall picture is not
/// the end of the list.
#[gpui::test]
fn a_column_glides_in_picture_in_picture(cx: &mut TestAppContext) {
    let dir = TempDir::new("pip-glide");
    let src = dir.0.join("Pictures");
    // Short, as the test goes on once it has glided to the end.
    picture(&src.join("p.png"), 60, 180, 40);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("right enter");
    assert!(h.wait_frame(0));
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.aspects.is_empty()).then_some(())).is_some());
    h.keys("p");
    let pip = h.read(|r| r.viewer.pip.window().unwrap());
    h.update(|r, cx| r.screens().show_library_for_pip(cx));
    h.update(|r, cx| {
        probe::hold_glides(true);
        r.viewer.panes[0].state_mut().play.slideshow = true;
        r.viewer.panes[0].state_mut().play.interval = Duration::from_secs(1);
        r.viewer.panes[0].state_mut().play.paused = false;
        r.viewer.panes[0].state_mut().list.order = PlayOrder::InOrder;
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
            .advance(Step::AUTO, cx);
    });
    assert!(h.read(|r| !r.viewer.panes[0].play.paused && r.viewer.panes[0].reading.column.scroll > 0.0), "it went on");
    let before = h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[0].reading.column.scroll));
    probe::hold_glides(false);
    for _ in 0..4 {
        h.cx.update(|_, cx| pip.update(cx, |_, window, _| window.refresh()).unwrap());
        h.settle();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[0].reading.column.scroll)) > before, "it glides");
}

/// What End did in one folder is not done again in the next, which starts at the
/// same place.
#[gpui::test]
fn end_in_one_folder_leaves_the_next_alone(cx: &mut TestAppContext) {
    let dir = TempDir::new("two-ends");
    let src = dir.0.join("Pictures");
    picture(&src.join("one/a.png"), 90, 60, 40);
    for k in 0..6u8 {
        picture(&src.join(format!("two/b{k}.png")), 60, 90, k * 40);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "a.png");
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.aspects.is_empty()).then_some(())).is_some());
    h.keys("end");
    let i = h.read(|r| r.base.lib.entries().named("b0.png")).unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, i, cx);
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].reading.column.aspects.len() > 2).then_some(())).is_some());
    assert_eq!(h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.column.scroll)), (Some(i), 0.0));
}

/// End pressed in private mode keeps what it shows out of the session, also when
/// the last page is read after the mode. A short last picture after a book stays,
/// and the book does not open.
#[gpui::test]
fn end_stays_private_and_on_the_last_picture(cx: &mut TestAppContext) {
    let dir = TempDir::new("private-end");
    let src = dir.0.join("Pictures");
    for k in 0..6u8 {
        picture(&src.join(format!("a{k}.png")), 60, 90, k * 40);
    }
    comic(&src.join("b.cbz"), (0..2).map(|k| png(36, 52, k * 20)));
    picture(&src.join("c.png"), 300, 60, 9);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "a0.png");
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.aspects.is_empty()).then_some(())).is_some());
    let last = h.read(|r| r.viewer.panes[0].items.last().copied());
    h.update(|r, cx| {
        r.toggle_private(cx);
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
            .go_to_end(true, cx);
        r.toggle_private(cx);
    });
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.column.aspects.values().any(|&a| a < 0.5).then_some(())).is_some()
    );
    assert_eq!(h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.book.is_none())), (last, true));
    assert!(h.read(|r| r.session().panes[0].is_none()));
}

/// End pressed before private mode, in a comic whose tall last page is read only
/// in it. The column goes down to the real end by itself, and the comic counts
/// as read in public.
#[gpui::test]
fn end_stays_public_when_the_page_is_read_in_private(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/long.cbz");
    comic(&path, (0..9).map(|k| png(60, if k == 8 { 600 } else { 90 }, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.in_column(&r.base.lib, 0).then_some(())).is_some());
    let place = |r: &Rosier| (r.viewer.panes[0].reading.page, r.viewer.panes[0].reading.column.scroll);
    let before = h.update(|r, cx| {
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
            .go_to_end(true, cx);
        r.toggle_private(cx);
        place(r)
    });
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.column.aspects.values().any(|&a| a > 5.0).then_some(())).is_some()
    );
    h.settle();
    assert_eq!(
        h.read(|r| (place(r) != before, r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.column().at_end()))),
        (true, true),
        "{before:?}"
    );
    h.update(|r, cx| r.toggle_private(cx));
    assert!(h.read(|r| r.session().panes[0].is_some()));
}

/// A PDF with an outline has its table of contents behind the page number. A
/// line goes to its page, and the chapter being read has the check. A comic
/// without one has no such button.
#[gpui::test]
fn the_table_of_contents_goes_to_a_chapter(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    rosier_media::book::tests::pdf_with_contents(&dir.join("a.pdf"));
    comic(&dir.join("b.cbz"), (1..=4).map(|k| png(60, 90, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let [a, b] =
        ["a.pdf", "b.cbz"].map(|name| h.wait_for(|r| r.base.lib.find(&dir.join(name).canonicalize().ok()?)).unwrap());
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes.first().is_some_and(|p| p.reading.has_contents()).then_some(())).is_some());
    let single = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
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
            .set_layout(Some(single), cx);
    });
    show_bars(&mut h);
    let at = |name: &str| crate::ui::drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).center();
    h.cx.simulate_click(at("contents-button"), Modifiers::none());
    h.settle();
    assert_eq!(
        h.read(|r| (r.viewer.controls.menu(), r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.chapter_shown()))),
        (Some((0, PaneMenu::Contents)), Some(0))
    );
    assert!(
        h.wait_for(|r| crate::viewer::books::Books::thumb(&r.base.pictures, &r.base.lib, &r.viewer.panes[0], 8))
            .is_some(),
        "the pages' pictures"
    );
    h.cx.simulate_click(at("chapter-1"), Modifiers::none());
    h.settle();
    assert_eq!(
        h.read(|r| (
            r.viewer.panes[0].reading.page,
            r.viewer.controls.menu(),
            r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.chapter_shown())
        )),
        (2, None, Some(1))
    );
    // Between two chapters it is the one before.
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
            .go_to_page(6, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.chapter_shown())), Some(2));
    // Two pages at a time, it is that of the later one.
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
            .set_layout(Some(rosier_media::book::Layout { spread: true, cover: true, ..single }), cx);
    });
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
            .go_to_page(7, cx);
    });
    assert_eq!(
        h.read(|r| (
            r.viewer.panes[0].reading.page,
            r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.chapter_shown())
        )),
        (7, Some(3))
    );
    // Another book without one closes it.
    show_bars(&mut h);
    h.cx.simulate_click(at("contents-button"), Modifiers::none());
    h.settle();
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|o| o.entry == b).then_some(())).is_some()
    );
    h.settle();
    assert!(h.read(|r| !r.viewer.panes.first().is_some_and(|p| p.reading.has_contents()) && !r.menu_open()));
    assert!(crate::ui::drawn_bounds("contents-button").is_none());
}

/// A page skipped from the filmstrip's menu is passed over, the pages left pair
/// up and no page gets another number. In the filmstrip it stays, can be looked
/// at and comes back.
#[gpui::test]
fn a_page_skipped_in_the_filmstrip_is_passed_over(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/ads.cbz");
    comic(&path, (0..7).map(|k| png(60, 90, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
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
            .set_layout(Some(LTR), cx);
    });
    let menu_on = |h: &mut Harness, k: usize| {
        show_bars(h);
        let at =
            drawn_bounds(&format!("strip-page-{k}")).unwrap_or_else(|| panic!("page {k} is in the strip")).center();
        h.cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
        h.cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::none());
        h.settle();
        assert_eq!(
            h.read(|r| (r.viewer.controls.menu(), r.viewer.books.menu_page().0)),
            (Some((0, PaneMenu::Page)), k)
        );
        let row = drawn_bounds("page-skip").expect("the menu is drawn").center();
        h.cx.simulate_click(row, Modifiers::none());
        h.settle();
        assert_eq!(h.read(|r| r.viewer.controls.menu()), None);
    };
    let turned = |h: &mut Harness| {
        h.keys("home");
        let mut seen = vec![h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter())];
        for _ in 0..6 {
            // Not on to the next file.
            if h.read(|r| r.viewer.panes[0].reading.page + 2 >= r.viewer.panes[0].reading.book.as_ref().unwrap().len())
            {
                break;
            }
            h.keys("right");
            seen.push(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()));
        }
        seen
    };
    assert_eq!(turned(&mut h), ["1 / 7", "2-3 / 7", "4-5 / 7", "6-7 / 7"]);
    menu_on(&mut h, 2);
    assert!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).skips(2)));
    assert_eq!(turned(&mut h), ["1 / 7", "2-4 / 7", "5-6 / 7", "7 / 7"]);
    show_bars(&mut h);
    assert!(drawn_bounds("strip-skipped-2").is_some() && drawn_bounds("strip-skipped-1").is_none());
    // Looked at, it is alone and goes again once another page shows.
    click_page(&mut h, 2);
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "3 / 7");
    // On to page 4, which page 2 has beside it.
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "2-4 / 7");
    assert_eq!(turned(&mut h), ["1 / 7", "2-4 / 7", "5-6 / 7", "7 / 7"]);
    // From it straight to another page, that page opens with its own pair.
    show_bars(&mut h);
    click_page(&mut h, 2);
    show_bars(&mut h);
    click_page(&mut h, 4);
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "5-6 / 7");
    // A bookmark on it opens it, not the page after.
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
            .go_to_orig_page(2, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "3 / 7");
    // Kept, in the database too, and taken away from the menu.
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let kept = h.wait_for(|_| {
        let shifts = crate::db::shifts(&crate::db::open(&db).ok()?).ok()?;
        shifts.values().any(|s| s.skipped == [2].into()).then_some(())
    });
    assert!(kept.is_some());
    menu_on(&mut h, 2);
    assert_eq!(turned(&mut h), ["1 / 7", "2-3 / 7", "4-5 / 7", "6-7 / 7"]);
}

/// The page on screen is skipped, and the next one shows. Read to the end past
/// a skipped last page, the comic is finished. All of its pages cannot go.
#[gpui::test]
fn skipping_the_page_on_screen_or_the_last_one(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/ads.cbz");
    comic(&path, (0..4).map(|k| png(60, 90, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    for vertical in [false, true] {
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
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
                .set_layout(Some(Layout { spread: false, vertical, ..LTR }), cx);
        });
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
                .go_to_page(1, cx);
        });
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
                .toggle_skip(1, cx);
        });
        assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "3 / 4", "vertical {vertical}");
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
                .toggle_skip(3, cx);
        });
        h.keys("end");
        h.settle();
        h.update(|r, cx| r.tick(cx));
        assert_eq!(h.read(|r| r.base.lib.resume_page(i)), None, "read through, vertical {vertical}");
        for page in [0, 2] {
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
                    .toggle_skip(page, cx);
            });
        }
        assert!(h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().len()) == 1, "one page stays");
        h.update(|r, cx| {
            (0..4).filter(|&k| r.viewer.panes[0].pages(&r.base.lib).skips(k)).collect::<Vec<_>>().into_iter().for_each(
                |k| {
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
                        .toggle_skip(k, cx);
                },
            );
        });
        assert_eq!(h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().len()), 4);
    }
}

/// Looked at in a column, a skipped page goes once it is scrolled off.
#[gpui::test]
fn a_skipped_page_leaves_the_column_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_book(&mut h, 8, COLUMN);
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
            .toggle_skip(2, cx);
    });
    let len = |h: &mut Harness| h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().len());
    assert_eq!(len(&mut h), 7);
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
            .go_to_place(2, cx);
    });
    assert_eq!((len(&mut h), h.read(|r| r.viewer.panes[0].reading.orig_page(r.viewer.panes[0].reading.page))), (8, 2));
    for _ in 0..200 {
        if h.read(|r| r.viewer.panes[0].reading.orig_page(r.viewer.panes[0].reading.page)) >= 5 {
            break;
        }
        h.update(|r, cx| {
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
                    0,
                )
                .scroll(60.0, cx)
        });
    }
    assert_eq!((len(&mut h), h.read(|r| r.viewer.panes[0].reading.orig_page(r.viewer.panes[0].reading.page))), (7, 5));
}

/// In a column of two pages a row, the rows pair anew when the skipped page
/// looked at goes. The place stays the start of a row.
#[gpui::test]
fn a_column_of_pairs_stands_on_a_row_when_a_skipped_page_goes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_book(&mut h, 7, Layout { spread: true, cover: true, ..COLUMN });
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
            .toggle_skip(2, cx);
    });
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
            .go_to_place(2, cx);
    });
    let len = |h: &mut Harness| h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().len());
    assert_eq!(len(&mut h), 7);
    for _ in 0..300 {
        if len(&mut h) == 6 {
            break;
        }
        h.update(|r, cx| {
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
                    0,
                )
                .scroll(40.0, cx)
        });
    }
    assert_eq!(len(&mut h), 6, "it went");
    h.read(|r| {
        let p = &r.viewer.panes[0];
        let rows = p.reading.layout.unwrap().rows_in(6, &|_| false).to_vec();
        assert!(rows.contains(&p.reading.page), "page {} of rows {rows:?}", p.reading.page);
    });
}

/// The filmstrip's menu goes with the book it is for, and with the strip.
/// Skipping another page keeps the half of a wide one on screen.
#[gpui::test]
fn the_page_menu_goes_with_its_book(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("a.cbz"), [(60, 90), (120, 90), (60, 90), (60, 90)].map(|(w, h)| png(w, h, 90)).into_iter());
    comic(&dir.join("b.cbz"), (0..4).map(|k| png(60, 90, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let [a, b] =
        ["a.cbz", "b.cbz"].map(|n| h.wait_for(|r| r.base.lib.find(&dir.join(n).canonicalize().ok()?)).unwrap());
    let open = |h: &mut Harness, i: EntryIx| {
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(
            h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|o| o.entry == i).then_some(()))
                .is_some()
        );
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
                .set_layout(Some(Layout { spread: false, ..LTR }), cx);
        });
        show_bars(h);
    };
    open(&mut h, nr(a.row()));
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
            .go_to_page(2, cx);
    });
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
            .toggle_skip(3, cx);
    });
    assert_eq!(
        h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[0].reading.orig_page(2))),
        (2, 1),
        "still the second half"
    );
    let with_menu = |h: &mut Harness| {
        show_bars(h);
        h.update(|r, cx| {
            r.viewer.controls.open_menu(0, PaneMenu::Page);
            cx.notify();
        });
        h.settle();
        assert!(h.read(|r| r.menu_open()));
    };
    with_menu(&mut h);
    open(&mut h, nr(b.row()));
    assert_eq!(h.read(|r| r.viewer.controls.menu()), None);
    with_menu(&mut h);
    h.update(|r, cx| {
        r.base.settings.filmstrip = false;
        cx.notify();
    });
    h.settle();
    assert!(h.read(|r| r.viewer.controls.menu().is_none() && !r.menu_open()));
}

/// The page before the last is skipped in private mode, in a comic opened before
/// it, and the last one shows. The comic is not finished by that.
#[gpui::test]
fn skipping_in_private_mode_reads_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_book(&mut h, 4, Layout { spread: false, ..LTR });
    let i = h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().entry);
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
            .go_to_page(2, cx);
    });
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(i)), Some(2));
    h.update(|r, cx| {
        r.toggle_private(cx);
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
            .toggle_skip(2, cx);
        r.toggle_private(cx);
        r.tick(cx);
    });
    assert_eq!(
        h.read(|r| (r.viewer.panes[0].pages(&r.base.lib).counter(), r.base.lib.resume_page(i))),
        ("4 / 4".to_owned(), Some(2))
    );
}

/// A page skipped in one pane leaves another one on the book where it was in its
/// tall page.
#[gpui::test]
fn skipping_a_page_leaves_another_pane_where_it_was(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("tall.cbz"));
    comic(&path, (1..=5).map(|k| png(60, 900, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.keys("2");
    h.update(|r, cx| {
        for ix in 0..2 {
            r.play_in_pane(ix, i, cx);
        }
    });
    let open =
        |r: &Rosier| r.viewer.panes.iter().all(|p| p.reading.book.is_some() && !p.items.is_empty()).then_some(());
    assert!(h.wait_for(open).is_some());
    h.update(|r, cx| {
        (0..2).for_each(|ix| {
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
                    ix,
                )
                .set_layout(Some(COLUMN), cx);
        });
    });
    assert!(h.wait_for(|r| r.viewer.panes.iter().all(|p| !p.reading.column.pages.is_empty()).then_some(())).is_some());
    h.update(|r, cx| {
        _ = r
            .viewer
            .strip_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                1,
            )
            .scroll(120.0, cx);
    });
    let at = |r: &Rosier| (r.viewer.panes[1].reading.page, r.viewer.panes[1].reading.column.scroll);
    let before = h.read(at);
    assert!(before.1 > 50.0, "{before:?}");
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
            .toggle_skip(3, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.iter().all(|p| !p.reading.column.pages.is_empty()).then_some(())).is_some());
    assert_eq!(h.read(at), before);
}
