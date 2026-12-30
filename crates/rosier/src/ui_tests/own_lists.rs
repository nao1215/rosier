//! Each pane goes through the list it was opened from, whatever the library shows since.

use super::opening::read_again;
use super::prompts::{found, prompted};
use super::stacks::{names, taken};
use super::*;
use crate::query::Query;
use rosier_media::book::Layout;
use rosier_media::test_dir::from_root;

/// A library of these files in one folder. A picture is as large a file as its place says, the
/// first the largest.
fn library(cx: &mut TestAppContext, files: &[&str]) -> (Harness, PathBuf) {
    let dir = TempDir::new("own-lists");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    files.iter().enumerate().for_each(|(k, name)| put(&src.join(name), 9 - k as u32));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let all = |r: &Rosier| (r.base.lib.entries().len() == files.len() && !r.base.ingest.is_reading()).then_some(());
    assert!(h.wait_for(all).is_some());
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    (h, src)
}

fn put(path: &Path, size: u32) {
    match path.extension().unwrap().to_str() {
        Some("mp4" | "webm") => _ = std::fs::copy(from_root("tests/fixtures/clip.webm"), path).unwrap(),
        Some("CR2") => {
            picture(&path.with_extension("tmp.jpg"), 30, 40, 7);
            std::fs::rename(path.with_extension("tmp.jpg"), path).unwrap();
        }
        _ => picture(path, 30 * size, 40 * size, size as u8),
    }
}

fn at(h: &mut Harness, dir: &Path, name: &str) -> EntryIx {
    h.read(|r| r.base.lib.find(&dir.join(name))).unwrap()
}

/// Opens `i` from the list `scope` in pane `ix`.
fn open(h: &mut Harness, ix: usize, scope: Scope, i: EntryIx) {
    h.update(|r, cx| {
        r.screens().browse(Some(ix), cx);
        r.set_scope(scope, cx);
        r.open(i, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[ix].on_screen().then_some(())).is_some());
}

fn sort(h: &mut Harness, by: SortBy) {
    h.update(|r, _| {
        r.browser.set_sort(by);
        r.browser.recompute_shown(&mut r.base);
    });
}

fn look_for(h: &mut Harness, text: &str) {
    h.update(|r, _| {
        r.browser.look_for(Query::new(text, false));
        r.browser.recompute_shown(&mut r.base);
    });
}

fn favor(h: &mut Harness, files: &[EntryIx]) {
    h.update(|r, cx| files.iter().for_each(|&i| r.marker().toggle_favorite(i, cx)));
}

fn list(h: &mut Harness, ix: usize) -> Vec<String> {
    names(h, |r| r.viewer.panes[ix].items.clone())
}

#[gpui::test]
fn another_picture_opened_brings_the_new_order_of_the_stars_too(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let [a, b, c, d] = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"].map(|n| at(&mut h, &dir, n));
    h.update(|r, cx| {
        [a, b, c, d].into_iter().for_each(|i| r.browser.set_rating(&mut r.base, i, 5, cx));
        r.set_split(2, cx);
    });
    open(&mut h, 0, Scope::Rated, b);
    open(&mut h, 1, Scope::Rated, a);
    h.keys("escape");
    h.update(|r, cx| r.browser.set_rating(&mut r.base, c, 4, cx));
    h.update(|r, cx| r.open(b, cx));
    assert_eq!([list(&mut h, 0), list(&mut h, 1)], [["a.jpg", "b.jpg", "d.jpg", "c.jpg"]; 2]);
}

#[gpui::test]
fn all_files_opened_again_leave_the_favorites_in_their_order(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
    let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, c, b]);
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::Favorites, a);
    open(&mut h, 1, Scope::All, a);
    h.keys("escape");
    h.update(|r, cx| r.open(a, cx));
    assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg", "b.jpg"]);
    assert_eq!(list(&mut h, 1), ["a.jpg", "b.jpg", "c.jpg"]);
}

/// The library is back on all files, and the pane on the pictures of the favorites.
#[gpui::test]
fn favorite_pictures_are_that_after_a_restart(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.mp4", "c.jpg"]);
    let [a, b, c] = ["a.jpg", "b.mp4", "c.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, b, c]);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.browser.filter_kind(KindFilter::Photos);
    });
    open(&mut h, 0, Scope::Favorites, a);
    h.update(|r, _| r.browser.filter_kind(KindFilter::All));
    open(&mut h, 1, Scope::All, c);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg"]);
    assert_eq!(list(&mut h, 1), ["a.jpg", "b.mp4", "c.jpg"]);
}

#[gpui::test]
fn a_raw_file_that_was_searched_for_is_back_after_a_restart(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.CR2", "a.jpg", "c.jpg"]);
    let raw = at(&mut h, &dir, "a.CR2");
    look_for(&mut h, ".cr2");
    h.update(|r, cx| r.open(raw, cx));
    h.settle();
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert_eq!(list(&mut h, 0), ["a.CR2"]);
}

/// Put aside or on screen, with the library on something else.
#[gpui::test]
fn favorites_put_back_keep_to_their_sort_behind_another_list(cx: &mut TestAppContext) {
    for away in [true, false] {
        let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
        let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        favor(&mut h, &[a, b, c]);
        sort(&mut h, SortBy::Size);
        h.update(|r, cx| r.set_split(2, cx));
        open(&mut h, 1, Scope::Favorites, a);
        sort(&mut h, SortBy::Name);
        open(&mut h, 0, Scope::All, b);
        if away {
            h.update(|r, cx| r.set_split(1, cx));
        }
        favor(&mut h, &[b]);
        favor(&mut h, &[b]);
        h.update(|r, cx| r.set_split(2, cx));
        assert_eq!(list(&mut h, 1), ["a.jpg", "b.jpg", "c.jpg"], "away {away}");
    }
}

/// The two side by side are those next to each other once the new one took its place.
#[gpui::test]
fn a_new_favorite_comes_between_two_side_by_side(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
    let [a, b, c] = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
    favor(&mut h, &[a, c]);
    h.update(|r, cx| r.set_split(2, cx));
    open(&mut h, 0, Scope::All, b);
    sort(&mut h, SortBy::Size);
    open(&mut h, 1, Scope::Favorites, a);
    let two = Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| r.viewer.reader_of(&mut r.base, 1).set_layout(Some(two), cx));
    assert!(h.wait_frame(1));
    let loads = h.read(|r| r.base.test_loads);
    favor(&mut h, &[b]);
    assert_eq!(list(&mut h, 1), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(h.read(|r| r.base.test_loads) > loads, "still the two from before");
}

#[gpui::test]
fn what_is_not_finished_takes_in_no_picture(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.mp4", "c.mp4"]);
    let a = at(&mut h, &dir, "a.mp4");
    h.update(|r, cx| {
        r.set_scope(Scope::Unfinished, cx);
        r.open(a, cx);
    });
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    put(&dir.join("b.jpg"), 2);
    put(&dir.join("d.mp4"), 2);
    read_again(&mut h);
    assert_eq!(list(&mut h, 0), ["a.mp4", "c.mp4", "d.mp4"]);
}

#[gpui::test]
fn a_raw_file_stays_out_of_a_search_for_jpegs(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.CR2", "a.jpg", "c.jpg"]);
    let a = at(&mut h, &dir, "a.jpg");
    look_for(&mut h, ".jpg");
    h.update(|r, cx| r.open(a, cx));
    std::fs::remove_file(dir.join("a.jpg")).unwrap();
    read_again(&mut h);
    assert_eq!(list(&mut h, 0), ["c.jpg"]);
}

/// The one on screen may be hidden too, and stays. A deleted tag has the library change its
/// list as well.
#[gpui::test]
fn hidden_pictures_leave_a_pane_that_is_on_one_of_them(cx: &mut TestAppContext) {
    for by_tag in [false, true] {
        let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg"]);
        let all = ["a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        let mut scope = Scope::All;
        if by_tag {
            for i in all {
                let id = h.read(|r| r.base.lib.entries()[i].id);
                h.update(|r, _| {
                    let marked = r.base.lib.change_tags(crate::tags::Change::Put { id, name: "owl".into(), on: true });
                    r.base.keep(marked);
                });
            }
            scope = Scope::Tag(Some("owl".into()));
        }
        open(&mut h, 0, scope, all[0]);
        h.keys("escape");
        h.update(|r, cx| all[..2].iter().for_each(|&i| r.marker().toggle_tile_hidden(i, cx)));
        h.update(|r, cx| if by_tag { r.marker().delete_tag("owl", cx) } else { r.set_scope(Scope::Favorites, cx) });
        assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg"], "by tag {by_tag}");
    }
}

#[gpui::test]
fn a_hide_undone_after_another_list_was_shown_is_in_its_place(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    let [a, b] = ["a.jpg", "b.jpg"].map(|n| at(&mut h, &dir, n));
    open(&mut h, 0, Scope::All, b);
    h.keys("escape");
    h.update(|r, cx| r.marker().toggle_tile_hidden(a, cx));
    h.update(|r, cx| r.go_split(cx));
    h.update(|r, cx| r.marker().hide_shown(0, cx));
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.marker().unhide_last(cx));
    assert_eq!(list(&mut h, 0), ["b.jpg", "c.jpg", "d.jpg"]);
}

#[gpui::test]
fn a_new_photo_is_where_its_date_puts_it(cx: &mut TestAppContext) {
    let mut h = taken(cx, &[("a.jpg", "2024:01:01 10:00:00"), ("c.jpg", "2022:01:01 10:00:00")]);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    sort(&mut h, SortBy::Taken);
    let a = at(&mut h, &dir, "a.jpg");
    h.update(|r, cx| r.open(a, cx));
    let new = dir.join("b.jpg");
    std::fs::write(&new, rosier_media::camera::tests::jpeg_taken_at("2023:01:01 10:00:00")).unwrap();
    read_again(&mut h);
    let known = |r: &Rosier| r.base.lib.learned.taken(r.base.lib.entries()[r.base.lib.find(&new)?].id);
    assert!(h.wait_for(known).is_some());
    h.settle();
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.jpg"]);
}

#[gpui::test]
fn a_picture_made_with_a_word_searched_away_leaves_the_pane(cx: &mut TestAppContext) {
    let dir = TempDir::new("searched-away");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    ["a.png", "c.png"].iter().for_each(|n| prompted(&src.join(n), "saffron fields"));
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 2).then_some(())).is_some());
    h.update(|r, cx| r.queues().toggle_search_prompts(cx));
    assert_eq!(found(&mut h, ".png -fox"), ["a.png", "c.png"]);
    h.update(|r, cx| r.open(r.browser.tiles.shown()[0], cx));
    prompted(&src.join("b.png"), "a fox");
    prompted(&src.join("d.png"), "a whale");
    read_again(&mut h);
    assert!(h.wait_for(|r| (r.base.ingest.prompts_left().is_none()).then_some(())).is_some());
    h.settle();
    assert_eq!(list(&mut h, 0), ["a.png", "c.png", "d.png"]);
}

/// A picture joins a pane of a search once its prompt is read, also with another list in the
/// library.
#[gpui::test]
fn a_prompt_read_later_joins_a_list_that_is_not_shown(cx: &mut TestAppContext) {
    let dir = TempDir::new("prompt-later");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(src.join("in")).unwrap();
    prompted(&src.join("in/b.png"), "a fox");
    prompted(&src.join("in/fox.png"), "a whale");
    prompted(&src.join("other.png"), "a whale");
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 3).then_some(())).is_some());
    let folder = h.read(|r| r.base.lib.sources()[0].path.join("in"));
    let fox = at(&mut h, &folder, "fox.png");
    h.update(|r, cx| {
        r.queues().toggle_search_prompts(cx);
        r.set_scope(Scope::Folder(folder.clone()), cx);
        r.browser.look_for(Query::new("fox", true));
        r.browser.recompute_shown(&mut r.base);
        r.open(fox, cx);
        r.screens().browse(None, cx);
        r.set_scope(Scope::All, cx);
        r.base.read_prompts(r.browser.listing(), cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].items.len() == 2).then_some(())).is_some());
    assert_eq!(list(&mut h, 0), ["b.png", "fox.png"]);
}

/// The search keeps what is in the box now, though it finds the same as before.
#[gpui::test]
fn a_search_that_finds_the_same_is_kept_as_typed(cx: &mut TestAppContext) {
    let (mut h, _) = library(cx, &["a.jpg", "b.jpg"]);
    for text in ["seed:123", "seed123"] {
        h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text(text, cx)));
        h.settle();
    }
    assert_eq!(h.read(|r| r.browser.listing().query.typed().to_owned()), "seed123");
}

/// A file goes back behind the one it was behind, also after the dates that came in moved that.
#[gpui::test]
fn a_hide_undone_follows_the_new_order_of_the_dates(cx: &mut TestAppContext) {
    let day = |d: u32| format!("2024:01:0{d} 10:00:00");
    let (a, b, c) = (day(1), day(2), day(3));
    let mut h = taken(cx, &[("a.jpg", &a), ("b.jpg", &b), ("c.jpg", &c)]);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    sort(&mut h, SortBy::Taken);
    let [first, middle] = ["a.jpg", "b.jpg"].map(|n| at(&mut h, &dir, n));
    open(&mut h, 0, Scope::All, middle);
    h.update(|r, cx| r.marker().hide_shown(0, cx));
    assert_eq!(list(&mut h, 0), ["c.jpg", "a.jpg"]);
    h.update(|r, cx| {
        let id = r.base.lib.entries()[first].id;
        let late = r.base.lib.learned.taken(id).unwrap() + 9 * 86_400;
        r.base.lib.learned.learn_taken(id, late);
        r.browser.reshow(&mut r.base);
        r.queues().order(|_| true, cx);
        r.marker().unhide_last(cx);
    });
    assert_eq!(list(&mut h, 0), ["a.jpg", "c.jpg", "b.jpg"]);
}

#[gpui::test]
fn a_hide_undone_follows_a_new_favorite(cx: &mut TestAppContext) {
    for away in [true, false] {
        let (mut h, dir) = library(cx, &["d.jpg", "a.jpg", "b.jpg", "c.jpg"]);
        let [d, a, b, c] = ["d.jpg", "a.jpg", "b.jpg", "c.jpg"].map(|n| at(&mut h, &dir, n));
        favor(&mut h, &[a, b, c]);
        sort(&mut h, SortBy::Size);
        h.update(|r, cx| r.set_split(2, cx));
        open(&mut h, 1, Scope::Favorites, a);
        open(&mut h, 0, Scope::Favorites, b);
        if away {
            h.update(|r, cx| r.set_split(1, cx));
        }
        h.update(|r, cx| r.marker().hide_shown(0, cx));
        favor(&mut h, &[d]);
        h.update(|r, cx| {
            r.marker().unhide_last(cx);
            r.set_split(2, cx);
        });
        assert_eq!([list(&mut h, 0), list(&mut h, 1)], [["d.jpg", "a.jpg", "b.jpg", "c.jpg"]; 2], "away {away}");
    }
}

/// A pane opened from a search in private mode goes on to another file after that mode. The
/// session does not have the search.
#[gpui::test]
fn a_search_of_private_mode_is_not_kept(cx: &mut TestAppContext) {
    let (mut h, dir) = library(cx, &["a.jpg", "b.jpg", "c.png"]);
    let a = at(&mut h, &dir, "a.jpg");
    h.update(|r, cx| r.toggle_private(cx));
    look_for(&mut h, ".jpg");
    open(&mut h, 0, Scope::All, a);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.viewer.stepper_of(&mut r.base, 0).by_hand(1, cx));
    h.settle();
    h.update(|r, _| r.save_session());
    let session = h.read(|r| std::fs::read_to_string(crate::session::file(r.base.saver.db_path())).unwrap());
    assert!(session.contains("b.jpg") && !session.contains("pane-search"), "{session}");
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    assert_eq!(list(&mut h, 0), ["a.jpg", "b.jpg", "c.png"]);
}
