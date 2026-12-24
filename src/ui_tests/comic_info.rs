//! A comic opened in the direction its ComicInfo.xml says, and what the
//! info panel shows of it.

use super::book_strip::open_archive;
use super::*;
use crate::book::Layout;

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
    open_archive(h, name, chosen, |path| crate::book::tests::zip_of(path, &files));
    h.read(|r| r.lib.path(r.panes[0].current().unwrap()).unwrap().to_path_buf())
}

fn rtl(h: &mut Harness) -> bool {
    h.read(|r| r.panes[0].layout.unwrap().rtl)
}

#[gpui::test]
fn a_comic_opens_in_the_direction_it_says(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_comic(&mut h, "western.cbz", Some("No"), None);
    assert!(!rtl(&mut h), "left to right");
    // Right goes on, from the cover to the first pair.
    h.keys("right");
    assert_eq!(h.read(|r| r.panes[0].page), 1);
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
    let kept = h.read(|r| (r.lib.layouts.len(), r.lib.layouts.contains_key(&path)));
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
    let comic = h.wait_for(|r| r.panes[0].info.as_ref()?.1.comic.clone()).unwrap();
    assert_eq!((comic.series.as_deref(), comic.title.as_deref()), (Some("S"), Some("T")));
    // Read again for a panel already open when the file changes.
    h.update(|r, cx| {
        r.panes[0].info = None;
        r.read_info(0, cx);
    });
    assert!(h.wait_for(|r| r.panes[0].info.as_ref()?.1.comic.clone()).is_some());
    open_comic(&mut h, "unsaid.cbz", None, None);
    assert!(h.read(|r| r.panes[0].info.as_ref().is_none_or(|(_, i)| i.comic.is_none())), "not the one before");
}
