//! A comic opened in the direction its ComicInfo.xml says, and what the
//! info panel shows of it.

use super::book_strip::open_archive;
use super::*;
use rosier_media::book::Layout;

/// Opens a comic of six pages whose ComicInfo.xml says `manga`, never set to
/// a layout unless `chosen`.
fn open_comic(h: &mut Harness, name: &str, manga: Option<&str>, chosen: Option<Layout>) -> PathBuf {
    let page = png(60, 90, 80);
    let names: Vec<String> = (0..6).map(|k| format!("{k:02}.png")).collect();
    let mut files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    let xml = manga.map(|m| {
        format!("<ComicInfo><Series>S</Series><Number>3</Number><Title>T</Title><Manga>{m}</Manga></ComicInfo>")
    });
    files.extend(xml.as_ref().map(|x| ("ComicInfo.xml", x.as_bytes())));
    open_archive(h, name, chosen, |path| rosier_media::book::tests::zip_of(path, &files));
    h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf())
}

fn rtl(h: &mut Harness) -> bool {
    h.read(|r| r.viewer.panes[0].reading.layout.unwrap().rtl)
}

#[gpui::test]
fn a_comic_opens_in_the_direction_it_says(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_comic(&mut h, "western.cbz", Some("No"), None);
    assert!(!rtl(&mut h), "left to right");
    // Right goes on, from the cover to the first pair.
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 1);
    open_comic(&mut h, "manga.cbz", Some("YesAndRightToLeft"), None);
    assert!(rtl(&mut h));
    // Neither the one before nor a guess decides for one that does not say.
    open_comic(&mut h, "western2.cbz", Some("No"), None);
    open_comic(&mut h, "unsaid.cbz", None, None);
    assert!(rtl(&mut h), "as books always opened");
}

#[gpui::test]
fn the_direction_chosen_for_a_comic_comes_first(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let chosen = Layout { rtl: true, ..Default::default() };
    let path = open_comic(&mut h, "western.cbz", Some("No"), Some(chosen));
    assert!(rtl(&mut h));
    // What the comic says is not kept as a choice of the user's.
    open_comic(&mut h, "western2.cbz", Some("No"), None);
    let kept = h.read(|r| (r.base.lib.layouts().len(), r.base.lib.layouts().contains_key(&path)));
    assert_eq!(kept, (1, true));
    // Two pages or one, it stays left to right.
    h.keys("b");
    assert!(h.wait_frame(0));
    assert!(!rtl(&mut h));
}

#[gpui::test]
fn the_info_panel_shows_what_a_comic_says(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_comic(&mut h, "western.cbz", Some("No"), None);
    h.keys("i");
    let comic = h.wait_for(|r| r.viewer.panes[0].info.as_ref()?.1.comic.clone()).unwrap();
    assert_eq!((comic.series.as_deref(), comic.title.as_deref()), (Some("S"), Some("T")));
    // Read again for a panel already open when the file changes.
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().info = None;
        r.viewer.details.read_info(&r.viewer.panes[0], &r.base.lib, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].info.as_ref()?.1.comic.clone()).is_some());
    open_comic(&mut h, "unsaid.cbz", None, None);
    assert!(h.read(|r| r.viewer.panes[0].info.as_ref().is_none_or(|(_, i)| i.comic.is_none())), "not the one before");
}

/// A page the comic has as two printed pages stands alone, and the pairs go on
/// after it. Shift+B on it pairs it all the same, and again leaves it alone.
#[gpui::test]
fn a_double_page_stands_alone_until_the_user_pairs_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let page = png(60, 90, 80);
    let names: Vec<String> = (0..7).map(|k| format!("{k:02}.png")).collect();
    let xml = r#"<ComicInfo><Manga>No</Manga><Pages><Page Image="0" Type="FrontCover"/><Page Image="3" DoublePage="true"/></Pages></ComicInfo>"#;
    let mut files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    files.push(("ComicInfo.xml", xml.as_bytes()));
    open_archive(&mut h, "double.cbz", None, |path| rosier_media::book::tests::zip_of(path, &files));
    let views = |h: &mut Harness| {
        h.keys("home");
        let mut out = Vec::new();
        for _ in 0..7 {
            let (n, now) = h.read(|r| {
                let p = &r.viewer.panes[0];
                let n = p.reading.book.as_ref().unwrap().len();
                (
                    n,
                    p.reading
                        .layout
                        .unwrap()
                        .shown_pages(p.reading.page, n, &r.viewer.panes[0].pages(&r.base.lib).alone())
                        .to_vec(),
                )
            });
            let last = now.last() == Some(&(n - 1));
            out.push(now);
            if last {
                break;
            }
            h.keys("right");
        }
        out
    };
    let as_it_says = vec![vec![0], vec![1, 2], vec![3], vec![4, 5], vec![6]];
    assert_eq!(views(&mut h), as_it_says);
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
            .go_to_page(3, cx);
    });
    h.keys("shift-b");
    assert_eq!(views(&mut h), [vec![0], vec![1, 2], vec![3, 4], vec![5, 6]]);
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
            .go_to_page(3, cx);
    });
    h.keys("shift-b");
    assert_eq!(views(&mut h), as_it_says);
    // Set alone in a version that did not read what the comic says, it stays so.
    let path = h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf());
    h.update(|r, _| {
        let e = r.base.lib.entries()[r.viewer.panes[0].current().unwrap()].clone();
        let (size, mtime, mtime_ns) = (e.size, e.mtime, e.mtime_ns);
        let set = crate::library::BookShift { size, mtime, mtime_ns, pages: [3].into(), ..Default::default() };
        r.base.lib.shifts_mut().set(&path, Some(set));
    });
    assert_eq!(views(&mut h), as_it_says);
    // Two pages from the first on takes in the cover the comic names.
    h.update(|r, cx| {
        let now = r.viewer.panes[0].reading.layout.unwrap();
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
            .set_layout(Some(Layout { cover: false, ..now }), cx);
    });
    assert_eq!(views(&mut h)[0], [0, 1]);
}

/// Cut in two, the halves of a double page are a pair, and Shift+B moves them
/// apart and together again.
/// Shift+B pairs a page the comic has alone with the one before or after it,
/// which it may have alone too. Pressed again it puts both back.
#[gpui::test]
fn shift_b_twice_leaves_the_pages_a_comic_has_alone_as_they_were(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let page = png(60, 90, 80);
    let names: Vec<String> = (0..7).map(|k| format!("{k:02}.png")).collect();
    let pairs = |r: &Rosier| {
        let p = &r.viewer.panes[0];
        let (l, n, alone) = (
            p.reading.layout.unwrap(),
            p.reading.book.as_ref().unwrap().len(),
            r.viewer.panes[0].pages(&r.base.lib).alone(),
        );
        (1..n).filter(|&k| l.view_start_in(k, &alone) < k).collect::<Vec<_>>()
    };
    for (name, says, at, before, after) in [
        ("one.cbz", vec![2], 2, vec![4, 6], vec![2, 4, 6]),
        ("two.cbz", vec![3, 4], 3, vec![2, 6], vec![2, 4, 6]),
        ("two-last.cbz", vec![3, 4], 4, vec![2, 6], vec![2, 5]),
    ] {
        let pages: String = says.iter().map(|k| format!(r#"<Page Image="{k}" DoublePage="true"/>"#)).collect();
        let xml = format!("<ComicInfo><Manga>No</Manga><Pages>{pages}</Pages></ComicInfo>");
        let mut files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
        files.push(("ComicInfo.xml", xml.as_bytes()));
        open_archive(&mut h, name, None, |path| rosier_media::book::tests::zip_of(path, &files));
        assert_eq!(h.read(pairs), before, "{name} as it says");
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
                .go_to_page(at, cx);
        });
        for want in [&after, &before, &after] {
            h.keys("shift-b");
            assert_eq!(h.read(pairs), *want, "{name}");
        }
    }
}

#[gpui::test]
fn shift_b_moves_the_halves_of_a_double_page(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pages: Vec<_> = (0..6).map(|k| png(if k == 3 { 120 } else { 60 }, 90, 80)).collect();
    let names: Vec<String> = (0..6).map(|k| format!("{k:02}.png")).collect();
    let xml = r#"<ComicInfo><Manga>No</Manga><Pages><Page Image="3" DoublePage="true"/></Pages></ComicInfo>"#;
    let mut files: Vec<(&str, &[u8])> = names.iter().map(String::as_str).zip(pages.iter().map(Vec::as_slice)).collect();
    files.push(("ComicInfo.xml", xml.as_bytes()));
    open_archive(&mut h, "halves.cbz", None, |path| rosier_media::book::tests::zip_of(path, &files));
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
    h.settle();
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].reading.book.as_ref()?.len() == 7).then_some(())).is_some(),
        "cut in two"
    );
    let shown = |h: &mut Harness| {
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
                .go_to_page(3, cx);
        });
        h.read(|r| {
            r.viewer.panes[0]
                .reading
                .layout
                .unwrap()
                .shown_pages(r.viewer.panes[0].reading.page, 7, &r.viewer.panes[0].pages(&r.base.lib).alone())
                .to_vec()
        })
    };
    for want in [vec![3, 4], vec![3], vec![3, 4]] {
        assert_eq!(shown(&mut h), want);
        h.keys("shift-b");
    }
}

/// Before an EPUB shows, the sizes of its first two pages are read, as it may
/// say they are a pair. A comic's cover stands alone.
#[gpui::test]
fn an_epub_opens_knowing_its_first_two_pages(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let page = png(60, 90, 80);
    for (name, want) in [("two.EPUB", 2), ("one.cbz", 1)] {
        open_archive(&mut h, name, None, |path| {
            rosier_media::book::tests::zip_of(path, &[("0.png", &page), ("1.png", &page)]);
        });
        let sizes =
            h.read(|r| r.viewer.sizes_to_open(&r.base.lib, &r.base.settings, 0, r.viewer.panes[0].current().unwrap()));
        assert_eq!(sizes, want, "{name}");
    }
}
